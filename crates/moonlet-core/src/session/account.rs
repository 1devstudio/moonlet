//! Workspaces and sections in the account state (X68, ADR 0014). A change
//! made here is found by comparing the state before and after it, so X32's
//! rules stay where they are; changes from other members are laid back onto
//! this member's state, mapping project identities to its own projects.
//!
//! A section's projects are one field each, `project:<origin>|<root>`, set
//! to the identity with its sort key or to `null` once removed, so two
//! members adding projects to one section at once both keep theirs.

use std::collections::{BTreeMap as Map, BTreeSet};

use moonlet_proto::types::{Change, ChangeOp, ChangeRef, HomeWait, ProjectIdentity, Stamp};

use crate::synced_folder::{Purge, Purges};
use serde_json::{Value, json};

use super::*;
use crate::account::{
    now_ms, Log, LogFile, Record, RecordKind, Version, key_between, log_owner, new_log_name,
};
use crate::identity::same_project;

const WORKSPACE: RecordKind = RecordKind::Workspace;
const SECTION: RecordKind = RecordKind::Section;
/// The prefix of a section's project fields.
const PROJECT: &str = "project:";
/// The ids of the workspace and the section every member makes when changes
/// from several members together left none, so they all make the same
/// ones. A deleted one stays deleted, so the next is `default-2` and so on.
const DEFAULT_WORKSPACE_ID: &str = "default";
const DEFAULT_SECTION_ID: &str = "default-section";
/// A workspace merged into another: its `into` (X68).
const MERGE: RecordKind = RecordKind::Merge;
/// A member, by its log's name: its `name`, as it calls itself.
const MEMBER: RecordKind = RecordKind::Member;
/// A design system or workspace design shared with every member (X71).
const DESIGN: RecordKind = RecordKind::Design;
/// A session, so every member knows which member runs it (X72).
const SESSION: RecordKind = RecordKind::Session;
/// A project's copied files, by project identity (X74).
const PROJECT_FILES: RecordKind = RecordKind::ProjectFiles;
/// A sign-in of Settings › Machines › Sign-ins (X75).
const SIGN_IN: RecordKind = RecordKind::SignIn;
const CLAUDE_DEFAULTS: RecordKind = RecordKind::ClaudeDefaults;
/// A member's worker settings, by worker id (X89).
const WORKER: RecordKind = RecordKind::Worker;

/// A project's approved heavy commands, by project identity (X89).
const HEAVY_APPROVAL: RecordKind = RecordKind::HeavyApproval;
/// The one field of an approval: `{commands, env}`, so the two lists of
/// one approval always go together.
const APPROVED: &str = "approved";

/// The central host that referees the records acting as permissions, by
/// its worker id (X89).
const REFEREE: RecordKind = RecordKind::Referee;
/// The field of a [`REFEREE`] record that says which host took the place of
/// the central host it is about (X127).
const REPLACED_BY: &str = "replaced_by";
/// A project's approved setup commands (X60): one field per command.
const SETUP_APPROVAL: RecordKind = RecordKind::SetupApproval;
const TEAM_FILES: RecordKind = RecordKind::TeamFiles;
const FOLDER_PURGE: RecordKind = RecordKind::FolderPurge;
/// The account-wide Git settings every member's change counts for (X55).
const GIT_DEFAULTS: RecordKind = RecordKind::GitDefaults;
/// The account-wide Git settings that remove worktrees and branches, on
/// origin too, and can turn off the warning about unpushed work (X55).
const GIT_ARCHIVE: RecordKind = RecordKind::GitArchive;
/// A teammate's fields every member's change counts for (X127).
const TEAMMATE: RecordKind = RecordKind::Teammate;
/// What a teammate may reach and spend (X127): counts from its home and the
/// central host alone.
const TEAMMATE_ACCESS: RecordKind = RecordKind::TeammateAccess;
/// A teammate's routine (X132).
const ROUTINE: RecordKind = RecordKind::Routine;
/// Whether a workspace's team is the same on every host (X127).
const TEAM_SYNC: RecordKind = RecordKind::TeamSync;
/// Where a teammate runs (X127): the central host's word alone.
const TEAMMATE_HOME: RecordKind = RecordKind::TeammateHome;
/// A project's setup on one member, as that member reports it, and the
/// answers apps on other members give it (X60, X62).
const SETUP: RecordKind = RecordKind::Setup;
/// The fields of a [`SETUP`] record only the member it names writes.
const SETUP_REPORT: [&str; 6] = ["state", "project", "identity", "command", "exit", "line"];

/// The records that act as permissions: whether a host takes other hosts'
/// heavy commands, which heavy commands and setup commands are approved,
/// and which files go between members although git ignores them (X89,
/// X74, X60).
/// The default mode of a new Claude session is one too (X122): it says
/// how much Claude does without asking on every member. Its record's model
/// and effort are not, and count from every member.
/// Whether a workspace's team files go between the Macs is one too
/// (X142): the central host's alone, never asked for. So is a synced
/// folder's purge, which removes a file from every Mac.
/// So is what archiving does with worktrees and branches (X55): the
/// central host's alone, asked for by a member's app. So is what a
/// teammate may reach and spend (X127): its home host's and the central
/// host's, never asked for. So is whether a workspace's team is the same
/// on every host (X127): the central host's alone, never asked for. So is
/// where a teammate runs (X127): the central host confirms its first home
/// and moves it, never asked for through the log.
const PERMISSIONS: [RecordKind; 11] =
    [WORKER, HEAVY_APPROVAL, PROJECT_FILES, SETUP_APPROVAL, CLAUDE_DEFAULTS, TEAM_FILES, FOLDER_PURGE, GIT_ARCHIVE, TEAMMATE_ACCESS, TEAM_SYNC, TEAMMATE_HOME];
/// What a host says that cannot use team sync yet (X127).
pub const TEAM_SYNC_LOCKED: &str = "Team sync is not available yet";
/// The kinds team sync (X127) keeps on the account log: a host it is locked
/// on ([`SessionManager::team_sync_available`]) goes by none of them.
const TEAM_SYNC_KINDS: &[RecordKind] = &[TEAM_SYNC, TEAMMATE_HOME, TEAMMATE_ACCESS, TEAMMATE, ROUTINE];
/// The permissions that count from the central host alone, never from
/// every member, not even before it referees them.
fn central_only(kind: &str) -> bool {
    [SETUP_APPROVAL, TEAM_FILES, FOLDER_PURGE, GIT_ARCHIVE, TEAM_SYNC, TEAMMATE_HOME].iter().any(|k| k.as_str() == kind)
}
/// The permissions a member asks its central host to make its own, once
/// its app made one: those of a project, for the whole account. A host's
/// worker settings are its own and the central host's to change.
const ASKED: [RecordKind; 5] = [HEAVY_APPROVAL, PROJECT_FILES, SETUP_APPROVAL, CLAUDE_DEFAULTS, GIT_ARCHIVE];

/// The worker id of the referee in `log` (X73, X89): the central host whose
/// account it shares, or this member itself when it has none. While a
/// member linked anew waits for its new central host to name its account,
/// the account named before still referees.
fn referee_of(log: &Log) -> Option<&str> {
    log.account().or(log.former_account()).or_else(|| log_owner(log.member()))
}

/// Who refereeing permissions in `log` counts as: this member, and the
/// central host that referees them; `None` while the central host wrote no
/// [`REFEREE`] record of its own, when every member's change counts, as
/// before X89's records had an author rule.
fn permission_gate(log: &Log) -> Option<(Option<&str>, &str)> {
    let referee = referee_of(log)?;
    refereed_by(log, referee).then(|| (log_owner(log.member()), referee))
}

/// Whether worker `referee` wrote its own [`REFEREE`] record in `log`.
fn refereed_by(log: &Log, referee: &str) -> bool {
    log.changes_of(REFEREE).any(|c| c.id == referee && log_owner(&c.stamp.member) == Some(referee))
}

/// Whether change `c` to a permission record counts for member `me`, whose
/// central host is `referee`: the central host's changes always do; a
/// host's worker settings count from that host too, a teammate's access
/// from its home in `homes` ([`teammate_homes`]), and a project's
/// approval and copied files from `me`, whose own app made them.
///
/// A setup approval counts from the central host alone: a setup runs
/// code on every member, and a member's own word for it would be the word
/// of any process there that can write its log (X60). So do team files
/// (X142): they put one Mac's pages on every other.
fn permission_counts(c: &Change, me: Option<&str>, referee: &str, homes: &Homes) -> bool {
    let Some(author) = log_owner(&c.stamp.member) else { return false };
    if author == referee {
        return true;
    }
    if central_only(&c.kind) {
        return false;
    }
    if c.kind == WORKER.as_str() {
        author == c.id
    } else if c.kind == TEAMMATE_ACCESS.as_str() {
        by_home(c, homes)
    } else {
        Some(author) == me
    }
}

/// Whether change `c` counts on from a central host this member had
/// before (X89), until its new one or this member's app sets the field
/// again. Not its setups, which run code on every member by themselves,
/// nor its team files: a new central host's user allows those again. Nor
/// what team sync writes, which has a rule of its own (X127).
fn kept_from_before(log: &Log, c: &Change) -> bool {
    ![SETUP_APPROVAL, TEAM_FILES].iter().chain(TEAM_SYNC_KINDS).any(|k| k.as_str() == c.kind) && log.from_former_central(c)
}

/// Each teammate's home, by teammate id: the worker id of the host that
/// runs its chat, and its number (X127, [`teammate_homes`]).
type Homes = Map<String, (String, u64)>;

/// Whether change `c` to a teammate's access comes from that teammate's
/// home in `homes`, and is not a claim to be its home, which counts only
/// through the central host ([`confirm_homes`]).
fn by_home(c: &Change, homes: &Homes) -> bool {
    let to_home = matches!(&c.op, ChangeOp::Set { field, .. } if field == HOME);
    !to_home && log_owner(&c.stamp.member).is_some_and(|author| homes.get(&c.id).is_some_and(|(h, _)| h == author))
}

/// The worker ids that own a log in `log`: the account's members. A cloud
/// machine never does (X63).
fn members_in(log: &Log) -> BTreeSet<String> {
    log.version().keys().filter_map(|n| log_owner(n)).map(String::from).collect()
}

/// The field and the value change `c` sets, if it does.
fn set_to(c: &Change) -> Option<(&str, &Value)> {
    if let ChangeOp::Set { field, value } = &c.op { Some((field, value)) } else { None }
}

/// The change that decides central host `referee`'s term in `log` (X127):
/// the one it last took over with, its own alone, or a record, by any
/// member, that another host took its place since, which ends the term. To
/// the central host itself that may be about a former worker id of its own.
fn took_over<'a>(log: &'a Log, referee: Option<&str>) -> Option<&'a Change> {
    let decides = |c: &&Change| match set_to(c) {
        Some(("since", _)) => log_owner(&c.stamp.member) == referee,
        Some((REPLACED_BY, by)) => by.is_string() && by.as_str() != referee,
        _ => false,
    };
    let formerly = |id: &str| referee == log_owner(log.member()) && log.former().iter().any(|n| log_owner(n) == Some(id));
    log.changes_of(REFEREE).filter(|c| referee == Some(c.id.as_str()) || formerly(&c.id)).filter(decides).max_by_key(|c| (c.stamp.ms, c.stamp.n, since(c).is_none()))
}

/// What names the term central host change `took` started; none if it ended one.
fn since(took: &Change) -> Option<&Value> {
    set_to(took).filter(|(f, _)| *f == "since").map(|(_, v)| v)
}

/// Whether the central host wrote `c` in the term it `took` over with (X127):
/// by its place in its log, as a copy of an older change keeps that one's time.
fn came_after(c: &Change, took: Option<&Change>) -> bool {
    took.is_none_or(|t| since(t).is_some() && if t.stamp.member == c.stamp.member { c.seq > t.seq } else { c.stamp > t.stamp })
}

/// The host whose taking over made teammates wait under central host
/// `referee`, by worker id, and when: the one that took its place, where it
/// has only heard of that, else itself.
fn asked_by<'a>(log: &'a Log, referee: &'a str) -> (&'a str, u64) {
    let said = log.changes_of(REFEREE).filter_map(|c| Some((c, set_to(c).filter(|(f, _)| *f == REPLACED_BY)?.1.as_str()?)));
    let about = said.filter(|(c, by)| *by == referee || c.id == referee);
    let last = about.max_by_key(|(c, by)| (*by != referee || log_owner(&c.stamp.member) == Some(referee), c.stamp.ms));
    last.map_or((referee, took_over(log, Some(referee)).map_or(0, |t| t.stamp.ms)), |(c, by)| (by, c.stamp.ms))
}

/// The teammates of `log` with no home in `homes` that had one before,
/// whichever central host gave it, counting then or not (X127), each with
/// the last: they wait for the user's choice. One a host gave itself while
/// alone in its account ([`SessionManager::set_central_here`]) is none.
fn waiting<'a>(log: &'a Log, homes: &Homes) -> Map<&'a str, &'a str> {
    let sets = |kind, of: &'static str| log.changes_of(kind).filter_map(move |c| set_to(c).filter(|(f, _)| *f == of).map(|(_, v)| (c, v)));
    let alone: Map<&str, u64> = sets(REFEREE, "alone").map(|(c, _)| (c.stamp.member.as_str(), c.seq)).collect();
    let hosts: Map<(&str, &Stamp), &str> = sets(TEAMMATE_HOME, "host").filter_map(|(c, v)| Some(((c.id.as_str(), &c.stamp), v.as_str()?))).collect();
    let mut given: Vec<_> = sets(TEAMMATE_HOME, "epoch").filter(|(c, _)| !homes.contains_key(&c.id) && alone.get(c.stamp.member.as_str()).is_none_or(|n| c.seq > *n)).filter_map(|(c, v)| Some((v.as_u64()?, &c.stamp, c.id.as_str()))).collect();
    given.sort();
    given.into_iter().filter_map(|(_, stamp, id)| Some((id, *hosts.get(&(id, stamp))?))).collect()
}

/// Each teammate's home in `log` (X127), whose central host is `referee`
/// once it referees permissions: the [`TEAMMATE_HOME`] the central host
/// wrote, its latest `host` with its `epoch`. Nothing else makes a home: a
/// host's claim only asks the central host to confirm it, and before the
/// central host referees, no teammate has one. One it wrote before it last
/// took over counts no more, nor any once its term ended ([`took_over`]). A home names a member, a
/// worker id that owns a log in the account: a cloud machine never does
/// (X63), so it is never a home. A home counts only whole ([`home_changes`]):
/// a host that has only the first part of a move lists none.
fn teammate_homes(log: &Log, referee: Option<&str>) -> Homes {
    let Some(referee) = referee else { return Homes::new() };
    let members = members_in(log);
    let took = took_over(log, Some(referee));
    let (latest, _) = latest_where(log, TEAMMATE_HOME, |c| log_owner(&c.stamp.member) == Some(referee) && came_after(c, took));
    let change = |id: &str, field: &str| latest.get(&(id.to_string(), field.to_string())).copied();
    let value = |c: &Change| match &c.op {
        ChangeOp::Set { value, .. } => Some(value.clone()),
        ChangeOp::Delete => None,
    };
    let ids: BTreeSet<&String> = latest.keys().map(|(id, _)| id).collect();
    ids.into_iter()
        .filter_map(|id| {
            let (host, epoch) = (change(id, "host")?, change(id, "epoch")?);
            // The number of the home before is older than this host.
            if (&host.stamp.member, host.stamp.ms) != (&epoch.stamp.member, epoch.stamp.ms) || epoch.stamp < host.stamp {
                return None;
            }
            let host = value(host)?.as_str().filter(|h| members.contains(*h))?.to_string();
            let epoch = value(epoch)?.as_u64().filter(|e| *e >= 1)?;
            Some((id.clone(), (host, epoch)))
        })
        .collect()
}

/// Each teammate's workspace in `log` (X127): the one the central host
/// `referee` wrote with its home, whatever any member writes then. Until
/// it did, the oldest one of the members that claim to be its home; and of
/// one nobody claims, the oldest.
fn teammate_workspaces(log: &Log, referee: Option<&str>) -> Map<String, String> {
    let claims = home_claims(log);
    let counts = |c: &Change| claims.get(c.id.as_str()).is_none_or(|by| log_owner(&c.stamp.member).is_some_and(|m| by.contains(m)));
    let text = |v: &Value| team_value(TEAMMATE, "workspace", v)?.as_str().map(String::from);
    let mut out: Map<String, String> = first_values_where(log, TEAMMATE, "workspace", counts).into_iter().filter_map(|(id, (_, v))| Some((id.to_string(), text(v)?))).collect();
    let (fixed, _) = latest_where(log, TEAMMATE_HOME, |c| referee.is_some() && log_owner(&c.stamp.member) == referee);
    for ((id, field), c) in fixed {
        if let ChangeOp::Set { value, .. } = &c.op
            && field == "workspace"
            && let Some(ws) = text(value)
        {
            out.insert(id, ws);
        }
    }
    out
}

/// The highest number a home of teammate `id` ever had in `log` (X127),
/// whichever central host gave it, counting now or not; 0 with none.
fn last_home_number(log: &Log, id: &str) -> u64 {
    let number = |c: &Change| match &c.op {
        ChangeOp::Set { field, value } if field == "epoch" => value.as_u64().filter(|e| *e < 1 << 52),
        _ => None,
    };
    log.changes_of(TEAMMATE_HOME).filter(|c| c.id == id).filter_map(number).max().unwrap_or(0)
}

/// The changes that make member `host` teammate `id`'s home, number
/// `epoch`, on `log` at `now`, with its `workspace` when that is not fixed
/// yet: all of one stamp, as a home counts only whole.
fn home_changes(log: &mut Log, now: u64, id: &str, host: &str, epoch: u64, workspace: Option<Value>) -> Vec<Change> {
    let mut out: Vec<Change> = Vec::new();
    for (field, value) in workspace.map(|w| ("workspace", w)).into_iter().chain([("host", json!(host)), ("epoch", json!(epoch))]) {
        let c = match out.first().map(|c| (c.stamp.ms, c.stamp.n)) {
            None => log.set(now, TEAMMATE_HOME, id, field, value),
            Some((ms, n)) => log.set_at(ms, n, TEAMMATE_HOME, id, field, value),
        };
        out.push(c);
    }
    out
}

/// The members that claim, in a change of their own, to be each
/// teammate's first home in `log` (X127): a `home` naming its own author,
/// a member that also wrote the teammate's `hired_at`, as a hire and the
/// switch's first write do. A claim naming another host is none, and so
/// is one from a member that never wrote its hire.
fn home_claims(log: &Log) -> Map<&str, BTreeSet<&str>> {
    let members = members_in(log);
    let mut hirers: BTreeSet<(&str, &str)> = BTreeSet::new();
    for c in log.changes_of(TEAMMATE) {
        if let (ChangeOp::Set { field, .. }, Some(author)) = (&c.op, log_owner(&c.stamp.member))
            && field == "hired_at"
        {
            hirers.insert((c.id.as_str(), author));
        }
    }
    let mut out: Map<&str, BTreeSet<&str>> = Map::new();
    for c in log.changes_of(TEAMMATE_ACCESS) {
        let ChangeOp::Set { field, value } = &c.op else { continue };
        let Some(author) = log_owner(&c.stamp.member).filter(|a| members.contains(*a)) else { continue };
        if field == HOME && value.as_str() == Some(author) && hirers.contains(&(c.id.as_str(), author)) {
            out.entry(c.id.as_str()).or_default().insert(author);
        }
    }
    out
}

/// On the central host, once it referees, confirms the first home of each
/// teammate in `log` that has none yet (X127), `before` being its log
/// before the changes just taken: the one member that claims it, or,
/// when several do, the one whose claim it held first. The central host
/// takes each member's changes as they come, so that claim reached it
/// first, whatever stamps the others give theirs. Only a claim to a
/// teammate it held before counts as first: one held before the hire
/// reached it proves nothing. Claims that reach it together confirm none:
/// the teammate waits for the user's choice. Each is confirmed as epoch
/// 1. A teammate let go is left alone, and so is one that had a home before
/// ([`waiting`]): it waits for the user's choice. Only while this host is the
/// referee of `log` and `central_here`, its link naming no central host:
/// one linked anew confirms none, even while it referees itself.
///
/// First it starts a new term when another host took its place since the
/// last ([`took_over`]): once for each such record, in the write that takes
/// it in. That passes every stamp within a day of this clock, and no later
/// one is taken in; one further ahead once this clock was set back waits
/// until it is within a day again, and nothing is written until then.
fn confirm_homes(before: &Log, log: &mut Log, central_here: bool, now: u64) -> Vec<Change> {
    let Some(me) = log_owner(log.member()).filter(|me| central_here && referee_of(log) == Some(*me)).map(str::to_string) else {
        return Vec::new();
    };
    if !refereed_by(log, &me) {
        return Vec::new();
    }
    let mut out = Vec::new();
    if took_over(log, Some(&me)).is_some_and(|t| since(t).is_none() && t.stamp.ms <= log.limit(now)) {
        out.push(log.set(now, REFEREE, &me, "since", json!(now)));
    }
    let homes = teammate_homes(log, Some(&me));
    let waiting = waiting(log, &homes);
    let open: Map<String, BTreeSet<String>> = home_claims(log)
        .into_iter()
        .filter(|(id, _)| !homes.contains_key(*id) && !waiting.contains_key(*id))
        .map(|(id, claims)| (id.to_string(), claims.into_iter().map(String::from).collect()))
        .collect();
    if open.is_empty() {
        return out;
    }
    let listed = |log: &Log| team_in(log).teammates.into_iter().map(|t| t.id).collect::<BTreeSet<String>>();
    let (now_listed, then_listed) = (listed(log), listed(before));
    let had = home_claims(before);
    let sole = |claims: Option<&BTreeSet<&str>>| claims.filter(|c| c.len() == 1).and_then(|c| c.first()).map(|m| m.to_string());
    let confirmed: Vec<(String, String)> = open
        .into_iter()
        .filter(|(id, _)| now_listed.contains(id))
        .filter_map(|(id, claims)| {
            let first = if claims.len() == 1 { claims.first().cloned() } else { None };
            let held = then_listed.contains(&id).then(|| sole(had.get(id.as_str()))).flatten();
            Some((id.clone(), first.or(held)?))
        })
        .collect();
    // Each one's workspace as its host wrote it is fixed with its home.
    let hosts: Map<&str, &str> = confirmed.iter().map(|(id, host)| (id.as_str(), host.as_str())).collect();
    let workspaces: Map<String, Value> = first_values_where(log, TEAMMATE, "workspace", |c| hosts.get(c.id.as_str()).is_some_and(|h| log_owner(&c.stamp.member) == Some(*h)))
        .into_iter()
        .filter_map(|(id, (_, v))| Some((id.to_string(), team_value(TEAMMATE, "workspace", v)?)))
        .collect();
    for (id, host) in confirmed {
        out.extend(home_changes(log, now, &id, &host, 1, workspaces.get(&id).cloned()));
    }
    out
}

/// The records of permission `kind` in `log`, counting only the changes
/// [`permission_counts`] takes once the central host referees them, and
/// those [`kept_from_before`].
fn permission_records(log: &Log, kind: RecordKind) -> Map<String, Record> {
    records_by_order(log, kind, counting(log, kind))
}

/// Whether a change to permission `kind` counts in `log`: one
/// [`permission_counts`] takes, or one [`kept_from_before`].
fn counting(log: &Log, kind: RecordKind) -> impl Fn(&Change) -> bool + '_ {
    let gate = permission_gate(log);
    let homes = if kind == TEAMMATE_ACCESS { teammate_homes(log, gate.map(|(_, referee)| referee)) } else { Homes::new() };
    let took = took_over(log, gate.map(|(_, referee)| referee));
    move |c| {
        kept_from_before(log, c)
            || match gate {
                // A resume dated later than it was written is as never set,
                // like a pause ([`latest_pauses`]).
                _ if set_to(c).is_some_and(|(f, at)| f == "resumed_at" && at.as_u64().is_some_and(|at| at > c.stamp.ms)) => false,
                // A teammate's access never counted from every member. It
                // counts from its home, and from the central host since it
                // took over (X127).
                _ if kind == TEAMMATE_ACCESS => by_home(c, &homes) || gate.is_some_and(|(_, r)| log_owner(&c.stamp.member) == Some(r) && came_after(c, took)),
                // Nor did setup approvals: they are newer than the referee.
                None => !central_only(kind.as_str()),
                Some((me, referee)) => permission_counts(c, me, referee, &homes),
            }
    }
}

/// The records of `kind` in `log` that the changes `keep` takes make, each
/// field as [`latest_where`] has it.
fn records_by_order(log: &Log, kind: RecordKind, keep: impl Fn(&Change) -> bool) -> Map<String, Record> {
    let mut out: Map<String, Record> = Map::new();
    for ((id, field), c) in latest_where(log, kind, keep).0 {
        if let ChangeOp::Set { value, .. } = &c.op {
            out.entry(id).or_default().insert(field, value.clone());
        }
    }
    out
}

/// The stamp of the change that counts for each field of each teammate and
/// routine in `log` (X127), by record id. A pause and a resume are one
/// thing, `paused_at`: the newest of the two.
fn team_stamps(log: &Log) -> Map<String, crate::team::Stamps> {
    let mut out: Map<String, crate::team::Stamps> = Map::new();
    let counts = counting(log, TEAMMATE_ACCESS);
    // Of one that waits for a home, whatever was set last.
    let waiting = waiting(log, &teammate_homes(log, permission_gate(log).map(|(_, r)| r)));
    let reach = |c: &Change| counts(c) || waiting.contains_key(c.id.as_str());
    let all = [latest_where(log, TEAMMATE, |_| true).0, latest_where(log, TEAMMATE_ACCESS, reach).0, latest_where(log, ROUTINE, |_| true).0];
    for ((id, field), c) in all.into_iter().flatten() {
        let field = if field == "resumed_at" { "paused_at".to_string() } else { field };
        out.entry(id).or_default().entry(field).and_modify(|s| *s = s.clone().max(c.stamp.clone())).or_insert_with(|| c.stamp.clone());
    }
    out
}

/// For each field of each record of `kind`, the change that gives it its
/// value among those `keep` takes, and the records deleted by one of them.
/// A change held as the link moved to another central host counts as made
/// no later than that move, so a clock that ran ahead before it passes
/// nothing set after it (X89); so does a central host's copy of one, which
/// says the same at its time and counter. What team sync writes keeps its
/// own time (X127).
fn latest_where<'a>(
    log: &'a Log,
    kind: RecordKind,
    keep: impl Fn(&Change) -> bool,
) -> (Map<(String, String), &'a Change>, BTreeSet<String>) {
    let mut moved: Map<(u64, u32), Vec<(&Change, u64)>> = Map::new();
    for c in log.changes_of(kind).filter(|_| !TEAM_SYNC_KINDS.contains(&kind)) {
        if let Some(at) = log.ahead_of_move(c) {
            moved.entry((c.stamp.ms, c.stamp.n)).or_default().push((c, at));
        }
    }
    let order = |c: &'a Change| {
        let same = moved.get(&(c.stamp.ms, c.stamp.n)).into_iter().flatten().filter(|(m, _)| m.id == c.id && m.op == c.op);
        (same.map(|(_, at)| *at).min().unwrap_or(c.stamp.ms), &c.stamp)
    };
    let mut latest: Map<(String, String), &Change> = Map::new();
    let mut deleted = BTreeSet::new();
    for c in log.changes_of(kind).filter(|c| keep(c)) {
        match &c.op {
            ChangeOp::Set { field, .. } => {
                let slot = latest.entry((c.id.clone(), field.clone())).or_insert(c);
                if order(c) > order(slot) {
                    *slot = c;
                }
            }
            ChangeOp::Delete => {
                deleted.insert(c.id.clone());
            }
        }
    }
    latest.retain(|(id, _), _| !deleted.contains(id));
    (latest, deleted)
}

/// Whether permission change `c` holds what its kind allows: a project's
/// approval as two lists of names, its copied files as patterns X74 takes
/// and a switch. Anything else is never made the central host's own.
fn permission_fits(c: &Change) -> bool {
    let ChangeOp::Set { field, value } = &c.op else { return false };
    let names = |v: Option<&Value>| v.and_then(Value::as_array).is_some_and(|l| l.iter().all(Value::is_string));
    match (c.kind.as_str(), field.as_str()) {
        (k, APPROVED) if k == HEAVY_APPROVAL.as_str() => names(value.get("commands")) && names(value.get("env")),
        (k, "patterns") if k == PROJECT_FILES.as_str() => {
            value.as_array().is_some_and(|l| l.iter().all(|p| p.as_str().is_some_and(|p| crate::copied_files::check_pattern(p).is_ok())))
        }
        (k, "cloud") if k == PROJECT_FILES.as_str() => value.is_boolean(),
        // Only the mode of a new session's defaults is asked for (X122).
        (k, "mode") if k == CLAUDE_DEFAULTS.as_str() => value.as_str().is_some_and(|v| claude_default_fits("mode", v)),
        (k, _) if k == CLAUDE_DEFAULTS.as_str() => false,
        (k, command) if k == SETUP_APPROVAL.as_str() => !command.trim().is_empty() && *value == Value::Bool(true),
        (k, field) if k == GIT_ARCHIVE.as_str() => c.id == GIT && GIT_ARCHIVE_FIELDS.contains(&field) && git_field_fits(field, value),
        _ => false,
    }
}

/// A member's worker settings as the account holds them (X89): each `None`
/// until set, which reads as off and 2 slots.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WorkerSettings {
    pub heavy: Option<bool>,
    pub slots: Option<u32>,
}

/// The sign-ins in `log` (X75), in their order: the records, and each
/// default that was never edited nor removed.
fn sign_ins_in(log: &Log) -> Vec<moonlet_proto::types::SignIn> {
    let removed: Vec<String> = default_sign_ins().into_iter().map(|e| e.id).filter(|id| log.is_deleted(SIGN_IN, id)).collect();
    let records = log.records(SIGN_IN);
    let text = |r: &Record, f: &str| r.get(f).and_then(Value::as_str).unwrap_or_default().to_string();
    let mut out: Vec<(String, moonlet_proto::types::SignIn)> = records
        .iter()
        .map(|(id, r)| {
            let entry = moonlet_proto::types::SignIn { id: id.clone(), name: text(r, "name"), login: text(r, "login"), check: text(r, "check") };
            (text(r, "order"), entry)
        })
        .collect();
    for (n, d) in default_sign_ins().into_iter().enumerate() {
        if !records.contains_key(&d.id) && !removed.contains(&d.id) {
            out.push((format!("default-{n}"), d));
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out.into_iter().map(|(_, e)| e).collect()
}

/// The one record of [`CLAUDE_DEFAULTS`] (X122).
const NEW_SESSION: &str = "new_session";

/// Whether `value` can be the default `field` of a new Claude session
/// (X122): one of the four modes, never `bypassPermissions`; one of the
/// efforts; a model's name as Claude Code writes them.
fn claude_default_fits(field: &str, value: &str) -> bool {
    match field {
        "mode" => ["auto", "manual", "acceptEdits", "plan"].contains(&value),
        "effort" => ["low", "medium", "high", "xhigh", "max"].contains(&value),
        "model" => (1..=100).contains(&value.len()) && value.chars().all(|c| c.is_ascii_alphanumeric() || "._-:[]".contains(c)),
        _ => false,
    }
}

/// The defaults in `log` (X122): each field's value when it fits, else as
/// never set. The mode acts as a permission: once the central host
/// referees those, it counts only from the central host and from this
/// member, whose own app set it. The model and effort count from every
/// member.
fn claude_defaults_in(log: &Log) -> moonlet_proto::types::ClaudeDefaults {
    let fits = |record: Map<String, Record>, f: &str| {
        let value = record.get(NEW_SESSION).and_then(|r| r.get(f)).and_then(Value::as_str);
        value.filter(|v| claude_default_fits(f, v)).map(str::to_string)
    };
    let all = records_by_order(log, CLAUDE_DEFAULTS, |_| true);
    moonlet_proto::types::ClaudeDefaults {
        model: fits(all.clone(), "model"),
        effort: fits(all, "effort"),
        mode: fits(permission_records(log, CLAUDE_DEFAULTS), "mode"),
    }
}

/// The one record of [`GIT_DEFAULTS`] and of [`GIT_ARCHIVE`] (X55).
const GIT: &str = "git";
/// The fields of [`GIT_DEFAULTS`]: they name new branches and remove
/// nothing, so they count from every member.
const GIT_DEFAULTS_FIELDS: [&str; 1] = ["branch_prefix"];
/// The fields of [`GIT_ARCHIVE`], which count from the central host alone.
const GIT_ARCHIVE_FIELDS: [&str; 6] =
    ["archive_worktree", "archive_branch", "delete_remote_branch", "warn_unpushed", "archive_on_merge", "archive_on_close"];
/// The longest branch prefix the account takes, in characters.
const BRANCH_PREFIX_MAX: usize = 100;

/// Whether Git setting `field` is the account's rather than each host's
/// own (X55).
pub fn account_git_field(field: &str) -> bool {
    GIT_DEFAULTS_FIELDS.contains(&field) || GIT_ARCHIVE_FIELDS.contains(&field)
}

/// Whether `value` can be account-wide Git setting `field` (X55): a prefix
/// git takes, of at most [`BRANCH_PREFIX_MAX`] characters; one of the
/// choices of the two archive menus; a switch.
fn git_field_fits(field: &str, value: &Value) -> bool {
    use moonlet_proto::types::{BranchOnArchive, WorktreeOnArchive};
    match field {
        "branch_prefix" => value
            .as_str()
            .is_some_and(|p| p.chars().count() <= BRANCH_PREFIX_MAX && crate::git_settings::prefix_error(p).is_none()),
        "archive_worktree" => value.is_string() && serde_json::from_value::<WorktreeOnArchive>(value.clone()).is_ok(),
        "archive_branch" => value.is_string() && serde_json::from_value::<BranchOnArchive>(value.clone()).is_ok(),
        "delete_remote_branch" | "warn_unpushed" | "archive_on_merge" | "archive_on_close" => value.is_boolean(),
        _ => false,
    }
}

/// The value of an archive field that removes least (X55).
fn careful_archive_value(field: &str) -> Value {
    match field {
        "archive_worktree" | "archive_branch" => json!("keep"),
        _ => json!(field == "warn_unpushed"),
    }
}

/// The account-wide Git settings in `log` (X55), by field. The branch
/// prefix counts from every member, as never set where it does not fit.
/// The archive fields act as a permission, counting from the central host
/// alone once it referees them, and from nobody before; one it set to a
/// value this version does not know counts as the most careful one.
fn git_account_in(log: &Log) -> Map<String, Value> {
    let mut out = Map::new();
    for (record, fields) in [(log.records(GIT_DEFAULTS), &GIT_DEFAULTS_FIELDS[..]), (permission_records(log, GIT_ARCHIVE), &GIT_ARCHIVE_FIELDS[..])] {
        let Some(r) = record.get(GIT) else { continue };
        for f in fields {
            let Some(v) = r.get(*f) else { continue };
            if git_field_fits(f, v) {
                out.insert(f.to_string(), v.clone());
            } else if GIT_ARCHIVE_FIELDS.contains(f) {
                out.insert(f.to_string(), careful_archive_value(f));
            }
        }
    }
    out
}

/// A host's Git settings `own` with the account's fields on top.
fn git_over(own: moonlet_proto::types::GitSettings, account: Map<String, Value>) -> moonlet_proto::types::GitSettings {
    let Ok(Value::Object(mut fields)) = serde_json::to_value(&own) else { return own };
    fields.extend(account);
    serde_json::from_value(Value::Object(fields)).unwrap_or(own)
}

/// The field of [`TEAMMATE_ACCESS`] that names a teammate's home.
const HOME: &str = "home";
/// The fields of [`TEAMMATE`], which every member's change counts for.
const TEAMMATE_FIELDS: [&str; 10] =
    ["workspace", "name", "role", "instructions", "color", "model", "effort", "reports_to", "hired_at", "paused_at"];
/// The field of a host's own [`WORKER`] record that says which taking over
/// it heard of last (X127).
const HEARD: &str = "heard";
/// The fields of [`TEAMMATE_ACCESS`]: what a teammate may reach and spend,
/// and its un-pausing, which turns its spending back on.
const ACCESS_FIELDS: [&str; 12] = [
    HOME,
    "mode",
    "chat_mode",
    "projects",
    "all_projects",
    "connectors",
    "board_changes",
    "approves_sessions",
    "edits_team",
    "max_sessions",
    "spend_per_day",
    "resumed_at",
];
/// The fields of [`ROUTINE`]. When it last ran is run state, each host's
/// own.
const ROUTINE_FIELDS: [&str; 7] = ["teammate", "name", "on", "when", "text", "working_days", "since"];

/// `value` as field `field` of a record of `kind` holds it (X127, X132):
/// trimmed where the team trims it; `None` when it does not fit the rules
/// the team applies to it.
fn team_value(kind: RecordKind, field: &str, value: &Value) -> Option<Value> {
    if !team_fields(kind).contains(&field) {
        return None;
    }
    let text = value.as_str();
    let names = || value.as_array().filter(|l| l.iter().all(Value::is_string)).map(|l| l.iter().filter_map(Value::as_str).map(String::from).collect::<Vec<_>>());
    let switch = || value.is_boolean().then(|| value.clone());
    match (kind, field) {
        (TEAMMATE, "workspace") | (TEAMMATE_ACCESS, HOME) | (ROUTINE, "teammate") => text.filter(|t| !t.is_empty()).map(Value::from),
        (TEAMMATE, "name") => text.and_then(|n| crate::team::checked_name(n).ok()).map(Value::from),
        (TEAMMATE, "role") => text.and_then(|r| crate::team::checked_role(r).ok()).map(Value::from),
        (TEAMMATE, "instructions") => text.map(|t| Value::from(t.trim())),
        (TEAMMATE, "color") => serde_json::from_value::<moonlet_proto::types::WorkspaceColor>(value.clone()).is_ok().then(|| value.clone()),
        (TEAMMATE, "model" | "effort") => text.filter(|v| crate::chat::plain_setting(v)).map(Value::from),
        // A teammate's id, or empty for the user.
        (TEAMMATE, "reports_to") => text.map(Value::from),
        (TEAMMATE, "hired_at" | "paused_at") | (TEAMMATE_ACCESS, "resumed_at") | (ROUTINE, "since") => value.as_u64().map(Value::from),
        (TEAMMATE_ACCESS, "mode") => text.filter(|m| crate::chat::check_mode(Some(m)).is_ok()).map(Value::from),
        (TEAMMATE_ACCESS, "chat_mode") => text.filter(|m| crate::team::CHAT_MODES.contains(m)).map(Value::from),
        // Projects by identity key, `<origin>|<root>`, the same on every
        // member. A project without a root commit is its host's alone and
        // never named here: only `all_projects` reaches it.
        (TEAMMATE_ACCESS, "projects") => names().filter(|l| l.iter().all(|k| !k.is_empty())).map(Value::from),
        (TEAMMATE_ACCESS, "connectors") => names().and_then(|l| crate::team::connectors(l).ok()).map(Value::from),
        (TEAMMATE_ACCESS, "all_projects" | "board_changes" | "approves_sessions" | "edits_team") | (ROUTINE, "on" | "working_days") => switch(),
        // Zero is no limit.
        (TEAMMATE_ACCESS, "max_sessions") => value.as_u64().filter(|n| *n <= u64::from(crate::team::MAX_SESSIONS_CAP)).map(Value::from),
        (TEAMMATE_ACCESS, "spend_per_day") => value.as_f64().and_then(|usd| crate::team::dollars(usd).ok()).map(Value::from),
        (ROUTINE, "name") => text.and_then(|n| crate::routines::checked_name(n).ok()).map(Value::from),
        (ROUTINE, "text") => text.and_then(|t| crate::routines::checked_text("the routine", t).ok()).map(Value::from),
        (ROUTINE, "when") => serde_json::from_value::<moonlet_proto::types::RoutineWhen>(value.clone())
            .ok()
            .and_then(|w| crate::routines::checked_when("the routine", w).ok())
            .and_then(|w| serde_json::to_value(w).ok()),
        _ => None,
    }
}

/// The fields of team record `kind`; none for another kind.
fn team_fields(kind: RecordKind) -> &'static [&'static str] {
    match kind {
        TEAMMATE => &TEAMMATE_FIELDS,
        TEAMMATE_ACCESS => &ACCESS_FIELDS,
        ROUTINE => &ROUTINE_FIELDS,
        _ => &[],
    }
}

/// For each record of `kind` in `log`, the stamp and value of the oldest
/// change to its `field`: a field fixed when the record is made.
fn first_values<'a>(log: &'a Log, kind: RecordKind, field: &str) -> Map<&'a str, (&'a Stamp, &'a Value)> {
    first_values_where(log, kind, field, |_| true)
}

/// [`first_values`] of the changes `keep` takes.
fn first_values_where<'a>(log: &'a Log, kind: RecordKind, field: &str, keep: impl Fn(&Change) -> bool) -> Map<&'a str, (&'a Stamp, &'a Value)> {
    let mut out: Map<&str, (&Stamp, &Value)> = Map::new();
    for c in log.changes_of(kind).filter(|c| keep(c)) {
        let ChangeOp::Set { field: f, value } = &c.op else { continue };
        if f != field {
            continue;
        }
        let slot = out.entry(c.id.as_str()).or_insert((&c.stamp, value));
        if c.stamp < *slot.0 {
            *slot = (&c.stamp, value);
        }
    }
    out
}

/// `fields` of team record `kind` as they go on the log, each value as
/// [`team_value`] keeps it; refused, whole, for a field that is not of
/// `kind`, one in `own` that a step of its own sets, or a value that does
/// not fit.
fn team_changes(kind: RecordKind, fields: &serde_json::Map<String, Value>, own: &[&str]) -> Result<Vec<(String, Value)>> {
    let mut out = Vec::new();
    for (field, value) in fields {
        if !team_fields(kind).contains(&field.as_str()) || own.contains(&field.as_str()) {
            bail!("{field} is not changed this way");
        }
        let Some(kept) = team_value(kind, field, value) else { bail!("{value} cannot be a {} {field}", match kind {
            ROUTINE => "routine's",
            _ => "teammate's",
        }) };
        out.push((field.clone(), kept));
    }
    Ok(out)
}

/// Field `field` of team record `r` of `kind`, as it counts: its value
/// when it fits.
fn counted(kind: RecordKind, r: &Record, field: &str) -> Option<Value> {
    r.get(field).and_then(|v| team_value(kind, field, v))
}

/// Sets in `log` those of `fields` of record `id` of `kind` that differ
/// from what counts in `now_log`.
fn set_changed_team(now_log: &Log, log: &mut Log, now: u64, kind: RecordKind, id: &str, fields: Vec<(String, Value)>) -> Vec<Change> {
    changed_team(now_log, kind, id, fields).into_iter().map(|(f, v)| log.set(now, kind, id, &f, v)).collect()
}

/// Those of `fields` of record `id` of `kind` that differ from what counts
/// in `log`.
fn changed_team(log: &Log, kind: RecordKind, id: &str, mut fields: Vec<(String, Value)>) -> Vec<(String, Value)> {
    let records = if kind == TEAMMATE_ACCESS { permission_records(log, kind) } else { log.records(kind) };
    let counts = records.get(id).cloned().unwrap_or_default();
    fields.retain(|(f, v)| counted(kind, &counts, f).as_ref() != Some(v));
    fields
}

/// The time and counter of a change member `me` made before it heard of the
/// switch `on` and brings now (X127): the switch's own, or right after
/// `held`, the change it replaces, where that is later. So whatever was set
/// later wins, also what `me` has not heard of yet.
fn brought_at(on: &Stamp, held: Option<&Stamp>, me: &str) -> (u64, u32) {
    let (ms, n) = held.map_or((on.ms, on.n), |h| (h.ms, h.n).max((on.ms, on.n)));
    match n.checked_add(1) {
        _ if held.is_none_or(|h| (ms, n, me) > (h.ms, h.n, h.member.as_str())) => (ms, n),
        Some(n) => (ms, n),
        None => (ms + 1, 0),
    }
}

/// Each member's name in `log` as it calls itself, by worker id (X71).
fn names_in(log: &Log) -> Map<String, String> {
    log.records(MEMBER).into_iter().filter_map(|(name, r)| Some((log_owner(&name)?.to_string(), r.get("name")?.as_str()?.to_string()))).collect()
}

/// Whether `log` names a member besides its own, as the list of the
/// account's Macs in Settings does.
fn has_others(log: &Log) -> bool {
    names_in(log).keys().any(|id| Some(id.as_str()) != log_owner(log.member()))
}

/// Refuses access field `field` of teammate `t` from host `me` unless it
/// is the teammate's home or the central host of `log` (X127): its referee,
/// the one named before while a member linked anew waits for its new one.
/// Host `me` changes it as that central host only while it is the central
/// host, `central_here`: linked anew, it is not until it is made so again.
/// The refusal names each host as the account calls it, else by its id.
fn may_change_access(log: &Log, me: &str, central_here: bool, t: &TeammateOnLog, field: &str) -> Result<()> {
    let central = referee_of(log).unwrap_or_default();
    if t.home.as_deref() == Some(me) || (central == me && central_here) {
        return Ok(());
    }
    let names = names_in(log);
    let name = |id: &str| names.get(id).cloned().unwrap_or_else(|| id.to_string());
    let home = t.home.as_deref().map_or(String::new(), |h| format!("{}, {}'s home, or ", name(h), t.name));
    bail!("only {home}the central host {} changes its {field}", name(central))
}

/// Refuses `boss`, as whom teammate `id` of `workspace` reports to, unless
/// it is empty (the user) or another listed teammate of that workspace.
fn check_manager(team: &TeamOnLog, id: &str, workspace: &str, boss: &Value) -> Result<()> {
    let boss = boss.as_str().unwrap_or_default();
    if boss.is_empty() || team.teammates.iter().any(|t| t.id == boss && t.id != id && t.workspace == workspace) {
        return Ok(());
    }
    bail!("no teammate {boss} on this team")
}

/// Teammate `t`'s fields of [`TEAMMATE`] that change after its hire, as
/// this host keeps them; a model or an effort never set is left out.
fn plain_of(t: &Teammate) -> Vec<(&'static str, Value)> {
    let mut out = vec![
        ("name", json!(t.name)),
        ("role", json!(t.role)),
        ("instructions", json!(t.instructions)),
        ("color", serde_json::to_value(t.color).unwrap_or(Value::Null)),
        ("reports_to", json!(t.reports_to.clone().unwrap_or_default())),
    ];
    out.extend(t.model.as_ref().map(|m| ("model", json!(m))));
    out.extend(t.effort.as_ref().map(|e| ("effort", json!(e))));
    out
}

/// Teammate `t`'s fields of [`TEAMMATE_ACCESS`] but its home, as this host
/// keeps them, with its projects as identity keys `projects`. No limit is
/// zero on the log.
fn access_of(t: &Teammate, projects: Vec<String>) -> Vec<(&'static str, Value)> {
    let mut out = vec![
        ("projects", json!(projects)),
        ("all_projects", json!(t.all_projects)),
        ("connectors", json!(t.connectors)),
        ("board_changes", json!(t.board_changes)),
        ("approves_sessions", json!(t.approves_sessions)),
        ("edits_team", json!(t.edits_team)),
        ("max_sessions", json!(t.max_sessions.unwrap_or(0))),
        ("spend_per_day", json!(t.spend_per_day.unwrap_or(0.0))),
    ];
    out.extend(t.mode.as_ref().map(|m| ("mode", json!(m))));
    out.extend(t.chat_mode.as_ref().map(|m| ("chat_mode", json!(m))));
    out
}

/// The narrower of a teammate's access in `counts` and in `last`, every
/// field: one never set is as at a hire.
fn narrower_access(counts: &Record, last: &Record) -> Record {
    let hired = json!({ "mode": "manual", "chat_mode": "manual", "max_sessions": crate::team::HIRED_MAX_SESSIONS, "spend_per_day": crate::team::HIRED_SPEND_PER_DAY,
        "projects": [], "all_projects": false, "connectors": [], "board_changes": false, "approves_sessions": false, "edits_team": false });
    let of = |r: &Record, f: &str| counted(TEAMMATE_ACCESS, r, f).or(hired.get(f).cloned());
    let every = |r: &Record| of(r, "all_projects") == Some(json!(true));
    let narrower = |f: &str| {
        let (a, b) = (of(counts, f)?, of(last, f)?);
        Some(match (&a, &b) {
            _ if f == HOME || f == "resumed_at" => return None,
            // One that reaches every project does so whatever its list.
            _ if f == "projects" && every(counts) => b,
            _ if f == "projects" && every(last) => a,
            (Value::Bool(a), Value::Bool(b)) => json!(*a && *b),
            (Value::Array(a), Value::Array(b)) => a.iter().filter(|v| b.contains(v)).cloned().collect(),
            // Any two modes have an order.
            (Value::String(a), _) => json!(crate::chat::spawned_mode(b.as_str(), Some(a)).unwrap_or(a.clone())),
            // A limit: zero is none.
            _ if b.as_f64() == Some(0.0) || (a.as_f64() > Some(0.0) && a.as_f64() < b.as_f64()) => a,
            _ => b,
        })
    };
    ACCESS_FIELDS.iter().filter_map(|f| Some((f.to_string(), narrower(f)?))).collect()
}

/// What teammate `id`, which waits for a home, may reach once the central
/// host `referee` gives it one on `host` (X127): the narrower of what those
/// two set before and what was set last.
fn access_on(log: &Log, id: &str, host: Option<&str>, referee: Option<&str>) -> Record {
    let by = |keep: &dyn Fn(Option<&str>) -> bool| log.records_where(TEAMMATE_ACCESS, |c| keep(log_owner(&c.stamp.member))).remove(id).unwrap_or_default();
    narrower_access(&by(&|m| m == host || m == referee), &by(&|_| true))
}

/// Takes into `t`, this host's own, what was narrowed in it on the log since
/// it was `kept`, where it is `log` with `stamps` (X127): the narrower of each
/// access value changed there, a pause, and a routine deleted there and not
/// changed here. Each is taken once, but always while it waits for the
/// user's choice of a home. One never set, or that this version does not
/// know, is as at a hire. Gives whether `t` changed.
pub(crate) fn take_narrowed(t: &mut Teammate, kept: &mut crate::team::Kept, log: &Teammate, stamps: &crate::team::Stamps) -> Result<bool> {
    let [here, was, theirs] = [&*t, &kept.row, log].map(|t| access_of(t, t.project_ids.clone()).into_iter().map(|(f, v)| (f.to_string(), v)).collect::<Record>()).map(|r| narrower_access(&r, &r));
    let (narrower, mut row, mut base) = (narrower_access(&here, &theirs), json!(t), json!(kept.row));
    let waits = matches!(log.home_wait, Some(HomeWait::Choose { .. }));
    for (f, stamp) in stamps.iter().filter(|(f, _)| *f != "paused_at" || log.paused) {
        let paused = json!(true);
        let (at, n) = match f.as_str() {
            "paused_at" => ("paused", Some(&paused)),
            "projects" => ("project_ids", narrower.get(f)),
            _ => (f.as_str(), narrower.get(f)),
        };
        let Some(n) = n.filter(|_| waits || kept.stamps.get(f).is_none_or(|k| stamp > k)) else { continue };
        // What it keeps of its own differs from the log's; the rest does not.
        // While it waits, what was changed here stays to be sent.
        let taken = if here.get(f) == was.get(f) { Some(n) } else if waits { was.get(f) } else { theirs.get(f) };
        for (of, was, now) in [(&mut row, &here, Some(n)), (&mut base, &was, taken)] {
            // A mode never set, once taken, is written out as the one it means.
            if let Some(now) = now.filter(|now| was.get(f) != Some(now) || now.is_string() && of[at].is_null()) {
                of[at] = now.clone();
            }
        }
        kept.stamps.insert(f.clone(), stamp.clone());
    }
    let mut row: Teammate = serde_json::from_value(row)?;
    kept.row = serde_json::from_value(base)?;
    let unchanged = |r: &moonlet_proto::types::Routine| kept.row.routines.iter().any(|k| k.id == r.id && routine_of(k) == routine_of(r));
    let gone: BTreeSet<String> = row.routines.iter().filter(|r| unchanged(r) && !log.routines.iter().any(|l| l.id == r.id)).map(|r| r.id.clone()).collect();
    [&mut row, &mut kept.row].into_iter().for_each(|of| of.routines.retain(|r| !gone.contains(&r.id)));
    Ok(std::mem::replace(t, row) != *t)
}

/// Routine `r`'s fields of [`ROUTINE`] that change after it is made, as
/// this host keeps them.
fn routine_of(r: &moonlet_proto::types::Routine) -> Vec<(&'static str, Value)> {
    vec![
        ("name", json!(r.name)),
        ("on", json!(r.on)),
        ("when", serde_json::to_value(&r.when).unwrap_or(Value::Null)),
        ("text", json!(r.text)),
        ("working_days", json!(r.working_days)),
    ]
}

/// Each value of teammate `t` and its routines that changes after its hire,
/// but a pause: its record's kind and id, its name in
/// [`TeammateOnLog::stamps`], and itself.
fn values_of(t: &Teammate, projects: Vec<String>) -> Vec<(RecordKind, String, String, Value)> {
    let of = |kind, id: &str, at: &str, l: Vec<(&'static str, Value)>| l.into_iter().map(|(f, v)| (kind, id.to_string(), format!("{at}{f}"), v)).collect::<Vec<_>>();
    let routines = t.routines.iter().flat_map(|r| of(ROUTINE, &r.id, &format!("{}/", r.id), routine_of(r).into_iter().chain([("teammate", json!(t.id)), ("since", json!(r.since))]).collect()));
    of(TEAMMATE, &t.id, "", plain_of(t)).into_iter().chain(of(TEAMMATE_ACCESS, &t.id, "", access_of(t, projects))).chain(routines).collect()
}

/// Whether `t`, this host's own, has a change since it was `kept` that goes on
/// the log (X127).
pub(crate) fn changed_here(t: &Teammate, kept: &Teammate) -> bool {
    let of = |t: &Teammate| (t.paused, values_of(t, t.project_ids.clone()));
    of(t) != of(kept)
}

/// `fields` of team record `kind` of `who`, each value as [`team_value`]
/// keeps it; one that does not fit is left out, and said so.
fn fitting<'a>(kind: RecordKind, who: &str, fields: impl IntoIterator<Item = (&'a str, Value)>) -> Vec<(String, Value)> {
    fields
        .into_iter()
        .filter_map(|(f, v)| {
            let kept = team_value(kind, f, &v);
            if kept.is_none() {
                tracing::warn!("{who}'s {f} is left off the account: it does not fit");
            }
            Some((f.to_string(), kept?))
        })
        .collect()
}

/// The changes host `me` sets in `log` for teammate `id`'s `fields`,
/// `(plain, access)` as [`team_changes`] gave them: each that differs from
/// what counts in `now_log`. Refused, whole, for an access field from a
/// host that is neither its home nor the central host, `central_here`, or
/// a manager not on its team.
fn fields_changed(now_log: &Log, log: &mut Log, me: &str, central_here: bool, id: &str, (plain, reach): (Vec<(String, Value)>, Vec<(String, Value)>)) -> Result<Vec<Change>> {
    let team = team_in(now_log);
    let t = team.teammates.iter().find(|t| t.id == id).with_context(|| format!("no teammate {id}"))?;
    if let Some(f) = reach.first().map(|(f, _)| f) {
        may_change_access(now_log, me, central_here, t, f)?;
    }
    if let Some((_, boss)) = plain.iter().find(|(k, _)| k == "reports_to") {
        check_manager(&team, id, &t.workspace, boss)?;
    }
    let now = now_ms();
    let mut changes = set_changed_team(now_log, log, now, TEAMMATE, id, plain);
    changes.extend(set_changed_team(now_log, log, now, TEAMMATE_ACCESS, id, reach));
    Ok(changes)
}

/// The pause of teammate `id` set in `log` (X127), none when it is paused
/// in `now_log` already. Any member pauses.
fn paused_now(now_log: &Log, log: &mut Log, id: &str) -> Result<Vec<Change>> {
    let t = team_in(now_log).teammates.into_iter().find(|t| t.id == id).with_context(|| format!("no teammate {id}"))?;
    if t.paused {
        return Ok(Vec::new());
    }
    // After the resume that counts, though it was dated ahead.
    let resumed = permission_records(now_log, TEAMMATE_ACCESS).remove(id).and_then(|r| counted(TEAMMATE_ACCESS, &r, "resumed_at"));
    let at = now_ms().max(resumed.and_then(|r| r.as_u64()).map_or(0, |r| r.saturating_add(1)));
    // Stamped no earlier than it says, or it reads as never set.
    Ok(vec![log.set(at, TEAMMATE, id, "paused_at", json!(at))])
}

/// The resume of teammate `id` host `me` sets in `log` (X127), none when it
/// is not paused in `now_log`. It turns spending back on, so it is refused
/// from a host that is neither its home nor the central host,
/// `central_here`.
fn resumed_now(now_log: &Log, log: &mut Log, me: &str, central_here: bool, id: &str) -> Result<Vec<Change>> {
    let t = team_in(now_log).teammates.into_iter().find(|t| t.id == id).with_context(|| format!("no teammate {id}"))?;
    may_change_access(now_log, me, central_here, &t, "resumed_at")?;
    if !t.paused {
        return Ok(Vec::new());
    }
    // After the latest pause, though a member dated it ahead.
    let at = now_ms().max(latest_pauses(now_log).get(id).map_or(0, |p| p.saturating_add(1)));
    Ok(vec![log.set(at, TEAMMATE_ACCESS, id, "resumed_at", json!(at))])
}

/// How one edit of an app changes a teammate's routines (X127, X132).
#[derive(Debug, Clone, PartialEq)]
pub enum RoutinesEdit {
    /// The whole list, as the app listed it: a routine left out is
    /// deleted, so it fits only a list read just now.
    Whole(Vec<moonlet_proto::types::Routine>),
    /// One routine added (an empty id) or changed by its id, and one
    /// deleted by its id: every other routine stays as the log holds it.
    One { set: Option<moonlet_proto::types::Routine>, delete: Option<String> },
}

/// Teammate `id`'s routines `given`, the whole list as the app sends it,
/// set in `log` against those it has in `now_log` (X132): checked and
/// numbered as [`crate::routines::clean`] does, with [`new_routine_id`]
/// for a new one. A new routine is made, a kept one gets the fields that
/// differ, and one not given is deleted.
fn routines_changed(now_log: &Log, log: &mut Log, id: &str, edit: RoutinesEdit) -> Result<Vec<Change>> {
    let team = team_in(now_log);
    let t = team.teammates.iter().find(|t| t.id == id).with_context(|| format!("no teammate {id}"))?;
    let kept: Vec<moonlet_proto::types::Routine> = t
        .routines
        .iter()
        .map(|r| moonlet_proto::types::Routine { id: r.id.clone(), name: r.name.clone(), on: r.on, when: r.when.clone(), text: r.text.clone(), working_days: r.working_days, since: r.since, last_ran: None })
        .collect();
    let given = match edit {
        RoutinesEdit::Whole(all) => all,
        RoutinesEdit::One { set, delete } => crate::routines::edited(&kept, set, delete.as_deref())?,
    };
    let now = now_ms();
    let wanted = crate::routines::clean(given, &kept, now, new_routine_id)?;
    let mut changes = Vec::new();
    for r in &wanted {
        let mut fields = fitting(ROUTINE, &r.name, routine_of(r).into_iter().chain([("since", json!(r.since))]));
        if !kept.iter().any(|k| k.id == r.id) {
            fields.push(("teammate".into(), json!(id)));
        }
        changes.extend(set_changed_team(now_log, log, now, ROUTINE, &r.id, fields));
    }
    for r in kept.iter().filter(|k| !wanted.iter().any(|w| w.id == k.id)) {
        changes.push(log.delete(now, ROUTINE, &r.id));
    }
    Ok(changes)
}

/// A new routine's id (X132): the same on every member, and never one
/// another member made.
pub fn new_routine_id() -> String {
    new_id()
}

/// Each teammate's latest pause in `log` (X127), by id: the latest
/// `paused_at` any member wrote, none dated after its own change. Every
/// member pauses; none takes a pause back by writing an older one.
fn latest_pauses(log: &Log) -> Map<&str, u64> {
    let mut out: Map<&str, u64> = Map::new();
    for c in log.changes_of(TEAMMATE) {
        let ChangeOp::Set { field, value } = &c.op else { continue };
        let Some(at) = value.as_u64().filter(|at| field == "paused_at" && *at <= c.stamp.ms) else { continue };
        let slot = out.entry(c.id.as_str()).or_insert(at);
        *slot = (*slot).max(at);
    }
    out
}

/// The team as the account log holds it (X127): nothing reads it yet.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TeamOnLog {
    /// The listed teammates, by hire.
    pub teammates: Vec<TeammateOnLog>,
    /// The pairs of listed teammates of one workspace with one name, in
    /// any case, by id: the app asks the user to let one go.
    pub same_name: Vec<(String, String)>,
    /// The teammates with more than [`crate::routines::ROUTINES_MAX`]
    /// routines, by id: the oldest are listed.
    pub routines_cut: Vec<String>,
}

/// A teammate as the account log holds it (X127): what every host shows of
/// it. Its token, its write folders and its chat are each host's own.
#[derive(Debug, Clone, PartialEq)]
pub struct TeammateOnLog {
    pub id: String,
    pub workspace: String,
    pub name: String,
    pub role: String,
    pub instructions: String,
    pub color: moonlet_proto::types::WorkspaceColor,
    pub model: Option<String>,
    pub effort: Option<String>,
    /// The listed teammate of its workspace it reports to; none is the
    /// user.
    pub reports_to: Option<String>,
    pub hired_at: u64,
    /// Paused later than its home or the central host resumed it.
    pub paused: bool,
    /// The worker id of the host that runs its chat: the one the central
    /// host confirmed or moved it to.
    pub home: Option<String>,
    /// Its home's number, which only goes up: 1 for the first home the
    /// central host confirmed, more after each move; 0 with no home.
    pub home_epoch: u64,
    /// The hosts that claim to be its first home, by worker id: more than
    /// one, and none confirmed, waits for the user's choice.
    pub claims: Vec<String>,
    /// Its last home, when it waits for the user's choice of one
    /// ([`waiting`]), and what it waits for.
    pub waits: Option<(String, HomeWait)>,
    pub access: AccessOnLog,
    /// Its routines, oldest first.
    pub routines: Vec<RoutineOnLog>,
    /// The stamp of the change each of its values came from.
    pub stamps: crate::team::Stamps,
}

/// What a teammate may reach and spend, as its home and the central host
/// set it (X127).
#[derive(Debug, Clone, PartialEq)]
pub struct AccessOnLog {
    pub mode: Option<String>,
    pub chat_mode: Option<String>,
    /// The projects it may work in, by identity key.
    pub projects: Vec<String>,
    pub all_projects: bool,
    pub connectors: Vec<String>,
    pub board_changes: bool,
    pub approves_sessions: bool,
    pub edits_team: bool,
    /// None is no limit. Never set, it is the hire's.
    pub max_sessions: Option<u32>,
    /// None is no limit. Never set, it is the hire's.
    pub spend_per_day: Option<f64>,
}

/// A teammate's routine as the account log holds it (X132).
#[derive(Debug, Clone, PartialEq)]
pub struct RoutineOnLog {
    pub id: String,
    pub name: String,
    pub on: bool,
    pub when: moonlet_proto::types::RoutineWhen,
    pub text: String,
    pub working_days: bool,
    pub since: u64,
}

/// The team in `log` (X127, X132), each value as never set where it does
/// not fit. A teammate is listed with a `workspace`, a `name` and a `role`
/// that fit, until it is let go; its `workspace` is the one it was hired
/// in ([`teammate_workspaces`]). Its access counts from its home and the central host
/// ([`permission_records`]). A routine is listed with a `name`, a `when`
/// and a `text` that fit, under the teammate it was made for while that
/// one is listed, [`crate::routines::ROUTINES_MAX`] at most.
fn team_in(log: &Log) -> TeamOnLog {
    use moonlet_proto::types::WorkspaceColor;
    let referee = permission_gate(log).map(|(_, referee)| referee);
    let homes = teammate_homes(log, referee);
    let claims = home_claims(log);
    let mut access = permission_records(log, TEAMMATE_ACCESS);
    let waiting = waiting(log, &homes);
    let heard = log.records_where(WORKER, |c| log_owner(&c.stamp.member) == Some(&c.id));
    let since = took_over(log, referee).and_then(since);
    let (by, at) = referee.map_or(("", 0), |r| asked_by(log, r));
    let by = names_in(log).remove(by);
    let pauses = latest_pauses(log);
    let mut stamps = team_stamps(log);
    let workspaces = teammate_workspaces(log, referee);
    let get = |kind: RecordKind, r: Option<&Record>, f: &str| r.and_then(|r| r.get(f)).and_then(|v| team_value(kind, f, v));
    let text = |kind: RecordKind, r: Option<&Record>, f: &str| get(kind, r, f).and_then(|v| v.as_str().map(String::from));
    let number = |kind: RecordKind, r: Option<&Record>, f: &str| get(kind, r, f).and_then(|v| v.as_u64());
    let switch = |kind: RecordKind, r: Option<&Record>, f: &str| get(kind, r, f).and_then(|v| v.as_bool()).unwrap_or(false);
    let names = |r: Option<&Record>, f: &str| get(TEAMMATE_ACCESS, r, f).and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default();

    let mut teammates = Vec::new();
    // An id names a folder on every host: one that could name another is
    // never listed.
    for (id, r) in log.records(TEAMMATE).iter().filter(|(id, _)| crate::team::is_team_id(id)) {
        let r = Some(r);
        let (Some(workspace), Some(name), Some(role)) =
            (workspaces.get(id).cloned(), text(TEAMMATE, r, "name"), text(TEAMMATE, r, "role"))
        else {
            continue;
        };
        let last = waiting.get(id.as_str()).copied();
        if last.is_some() {
            let resumed = access.remove(id).and_then(|mut r| r.remove("resumed_at")).map(|v| ("resumed_at".to_string(), v));
            access.insert(id.clone(), access_on(log, id, log_owner(log.member()), referee).into_iter().chain(resumed).collect());
        }
        let a = access.get(id);
        let resumed = number(TEAMMATE_ACCESS, a, "resumed_at").unwrap_or(0);
        teammates.push(TeammateOnLog {
            id: id.clone(),
            workspace,
            name,
            role,
            instructions: text(TEAMMATE, r, "instructions").unwrap_or_default(),
            color: get(TEAMMATE, r, "color").and_then(|v| serde_json::from_value(v).ok()).unwrap_or(WorkspaceColor::Clay),
            model: text(TEAMMATE, r, "model"),
            effort: text(TEAMMATE, r, "effort"),
            reports_to: text(TEAMMATE, r, "reports_to").filter(|b| !b.is_empty()),
            hired_at: number(TEAMMATE, r, "hired_at").unwrap_or(0),
            paused: pauses.get(id.as_str()).copied().unwrap_or(0) > resumed,
            home: homes.get(id).map(|(h, _)| h.clone()),
            home_epoch: homes.get(id).map_or(0, |(_, e)| *e),
            claims: claims.get(id.as_str()).map(|c| c.iter().map(|m| m.to_string()).collect()).unwrap_or_default(),
            waits: last.map(|h| {
                let unheard = since.is_none_or(|s| last != referee && heard.get(h).and_then(|r| r.get(HEARD)) != Some(s));
                (h.to_string(), HomeWait::Choose { unheard, by: by.clone(), at })
            }),
            access: AccessOnLog {
                mode: text(TEAMMATE_ACCESS, a, "mode"),
                chat_mode: text(TEAMMATE_ACCESS, a, "chat_mode"),
                projects: names(a, "projects"),
                all_projects: switch(TEAMMATE_ACCESS, a, "all_projects"),
                connectors: names(a, "connectors"),
                board_changes: switch(TEAMMATE_ACCESS, a, "board_changes"),
                approves_sessions: switch(TEAMMATE_ACCESS, a, "approves_sessions"),
                edits_team: switch(TEAMMATE_ACCESS, a, "edits_team"),
                max_sessions: number(TEAMMATE_ACCESS, a, "max_sessions")
                    .map_or(Some(crate::team::HIRED_MAX_SESSIONS), |n| u32::try_from(n).ok().filter(|n| *n > 0)),
                spend_per_day: get(TEAMMATE_ACCESS, a, "spend_per_day")
                    .and_then(|v| v.as_f64())
                    .map_or(Some(crate::team::HIRED_SPEND_PER_DAY), |usd| Some(usd).filter(|usd| *usd > 0.0)),
            },
            routines: Vec::new(),
            stamps: stamps.remove(id).unwrap_or_default(),
        });
    }
    teammates.sort_by(|a, b| (a.hired_at, &a.id).cmp(&(b.hired_at, &b.id)));

    // A manager that is not listed, or of another workspace, is the user.
    let listed: Vec<(String, String)> = teammates.iter().map(|t| (t.id.clone(), t.workspace.clone())).collect();
    for t in &mut teammates {
        let fits = |boss: &String| *boss != t.id && listed.iter().any(|(id, w)| id == boss && *w == t.workspace);
        t.reports_to = t.reports_to.take().filter(fits);
    }

    let owners = first_values(log, ROUTINE, "teammate");
    let named = first_values(log, ROUTINE, "name");
    let mut routines: Map<String, Vec<(&Stamp, RoutineOnLog)>> = Map::new();
    for (id, r) in log.records(ROUTINE).iter().filter(|(id, _)| crate::team::is_team_id(id)) {
        let r = Some(r);
        let teammate = owners.get(id.as_str()).and_then(|(_, v)| team_value(ROUTINE, "teammate", v));
        let (Some(teammate), Some(name), Some(when), Some(text), Some((first, _))) = (
            teammate.and_then(|t| t.as_str().map(String::from)),
            text(ROUTINE, r, "name"),
            get(ROUTINE, r, "when").and_then(|v| serde_json::from_value(v).ok()),
            text(ROUTINE, r, "text"),
            named.get(id.as_str()),
        ) else {
            continue;
        };
        let routine = RoutineOnLog {
            id: id.clone(),
            name,
            on: switch(ROUTINE, r, "on"),
            when,
            text,
            working_days: switch(ROUTINE, r, "working_days"),
            since: number(ROUTINE, r, "since").unwrap_or(0),
        };
        routines.entry(teammate).or_default().push((first, routine));
    }
    let mut routines_cut = Vec::new();
    for t in &mut teammates {
        let mut own = routines.remove(&t.id).unwrap_or_default();
        own.sort_by(|a, b| (a.0, &a.1.id).cmp(&(b.0, &b.1.id)));
        if own.len() > crate::routines::ROUTINES_MAX {
            own.truncate(crate::routines::ROUTINES_MAX);
            routines_cut.push(t.id.clone());
        }
        t.routines = own.into_iter().map(|(_, r)| r).collect();
        for r in &t.routines {
            t.stamps.extend(stamps.remove(&r.id).unwrap_or_default().into_iter().map(|(f, s)| (format!("{}/{f}", r.id), s)));
        }
    }

    let mut same_name = Vec::new();
    for (i, a) in teammates.iter().enumerate() {
        for b in &teammates[i + 1..] {
            if a.workspace == b.workspace && a.name.to_lowercase() == b.name.to_lowercase() {
                same_name.push((a.id.clone(), b.id.clone()));
            }
        }
    }
    TeamOnLog { teammates, same_name, routines_cut }
}

/// The sign-ins every account starts with (X75), under ids of their own so
/// every member edits the same ones.
fn default_sign_ins() -> Vec<moonlet_proto::types::SignIn> {
    let entry = |id: &str, login: &str, check: &str| moonlet_proto::types::SignIn {
        id: id.into(),
        name: id.into(),
        login: login.into(),
        check: check.into(),
    };
    vec![
        entry("gh", "gh auth login --web", "gh auth status"),
        entry("gcloud", "gcloud auth login", "gcloud auth print-access-token"),
    ]
}
/// A session record's fields only its maker and the central host change:
/// who owns it, the ownership number and the pin (X73).
const OWNERSHIP: &[&str] = &["owner", "epoch", "pinned"];

/// A session record's fields left out until first set: Pin to top and
/// Move under (X112), its labels (X130), and the PRs it opened and the ones
/// taken out of that list (X140).
const UNTIL_SET: &[&str] = &["pinned_top", "parent", "labels", "prs", "pr_unlinked"];

type Listener = Arc<dyn Fn(Vec<Change>) + Send + Sync>;
type Applied = Arc<dyn Fn(&[Change]) + Send + Sync>;


pub(super) struct Account {
    log: Log,
    path: PathBuf,
    listener: Option<Listener>,
    /// Called with the changes taken from other members.
    applied: Vec<Applied>,
    /// The account's sessions as [`session_view`] worked them out last, and
    /// the [`Log::rev`] of the log they were worked out from: every
    /// `session.*` request on a central host reads them, and working them
    /// out goes through the whole log.
    view: std::sync::Mutex<Option<(u64, Arc<SessionView>)>>,
    /// The account's [`FOLDER_PURGE`] records as one map, and the
    /// [`Log::rev`] it was built from: built once per log, never the
    /// records scanned per file (Edgar a9).
    purges: std::sync::Mutex<Option<(u64, Arc<Purges>)>>,
}

/// The account's sessions, and those that ended by a delete that counts
/// ([`session_view`]).
type SessionView = (Map<String, Record>, BTreeSet<String>);

/// A log with the changes of one request, written beside the log until the
/// state that goes with them is saved: a state that cannot be saved leaves
/// the log as it was, so the edit does not come back after a restart.
pub(super) struct Staged {
    log: Log,
    pub(super) changes: Vec<Change>,
    file: Option<PathBuf>,
}

impl Account {
    /// The account's sessions in the log now ([`session_view`]), worked out
    /// again only once the log changed.
    fn sessions(&self) -> Arc<SessionView> {
        let mut kept = self.view.lock().unwrap();
        if let Some((rev, view)) = kept.as_ref()
            && *rev == self.log.rev()
        {
            return view.clone();
        }
        let view = Arc::new(session_view(&self.log));
        *kept = Some((self.log.rev(), view.clone()));
        view
    }

    /// The changes that turn `old` into `new`, staged.
    pub(super) fn stage(&self, old: &State, new: &State) -> Result<Staged> {
        let mut log = self.log.clone();
        let changes = diff(old, new, &mut log, now_ms());
        let file = if changes.is_empty() {
            None
        } else {
            // Flushed, but for its folder: [`Self::commit`] moves it into
            // place and flushes the folder then.
            let staged = self.path.with_extension("json.staged");
            write_log(&staged, &log, false)?;
            Some(staged)
        };
        Ok(Staged { log, changes, file })
    }

    /// The account after the state was saved: the staged log becomes the
    /// log. One that cannot be moved into place is said in the log and kept
    /// in memory, so the next save writes it.
    pub(super) fn commit(&mut self, staged: Staged) -> Vec<Change> {
        if let Some(file) = &staged.file
            && let Err(e) = std::fs::rename(file, &self.path).and_then(|()| crate::paths::sync_dir(&self.path))
        {
            tracing::warn!("cannot save the account's changes: {e}");
        }
        self.log = staged.log;
        staged.changes
    }
}

impl Staged {
    /// Forgets the staged changes: the state they went with was not saved.
    pub(super) fn discard(self) {
        if let Some(file) = self.file {
            let _ = std::fs::remove_file(file);
        }
    }

    pub(super) fn log(&self) -> &Log {
        &self.log
    }
}

/// Writes `log` to `path` whole or not at all ([`crate::paths::write_whole`]),
/// readable only by the user, as it names the user's projects and the
/// machines they work on. A power cut while it is written must never leave
/// a log that cannot be read: one made again knows no other member's
/// sessions.
fn write_private(path: &Path, log: &Log) -> Result<()> {
    write_log(path, log, true)
}

/// [`write_private`], flushing the folder only when `whole`.
fn write_log(path: &Path, log: &Log, whole: bool) -> Result<()> {
    if let Some(dir) = path.parent() {
        crate::paths::ensure_private_dir(dir)?;
    }
    let bytes = serde_json::to_vec(&log.to_file())?;
    if whole {
        crate::paths::write_whole(path, &bytes, 0o600)?;
    } else {
        crate::paths::write_flushed(path, &bytes, 0o600)?;
    }
    Ok(())
}

impl SessionManager {
    /// Shares this member's workspaces and sections (X68). The first time,
    /// they become the changes of a new log named after `member`, keeping
    /// their ids. A log that cannot be read is kept aside, each time under a
    /// name of its own, and made again from the state the same way; its
    /// changes are stamped as old as can be, so they give way to every
    /// change the other members made.
    pub fn attach_account(&self, path: PathBuf, member: &str) -> Result<()> {
        let mut lost = false;
        let file = match std::fs::read(&path) {
            Ok(bytes) => match serde_json::from_slice::<LogFile>(&bytes) {
                Ok(f) => Some(f),
                Err(e) => {
                    // Never over an earlier one, even from the same millisecond.
                    let bad = crate::paths::keep_aside(&path)?;
                    tracing::warn!(
                        "cannot read {} ({e}); kept it as {}",
                        path.display(),
                        bad.display()
                    );
                    lost = true;
                    None
                }
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(e).with_context(|| format!("cannot read {}", path.display())),
        };
        let mut st = self.state.lock().unwrap();
        let log = match file {
            Some(f) => {
                // A log named after another worker id (link.json was made
                // again) goes on under a new name: its central host takes
                // changes only under this machine's worker id. It takes over
                // the old log's changes, so those made before still get
                // there, and the old name stays reserved.
                let old = f.member.clone();
                let renamed = log_owner(&old) != Some(member);
                let mut log = Log::from_file(LogFile {
                    member: if renamed {
                        new_log_name(member)
                    } else {
                        old.clone()
                    },
                    ..f
                });
                if renamed {
                    log.adopt(&old);
                    write_private(&path, &log)?;
                }
                let mut next = st.clone();
                lay_onto(&mut next, &log);
                self.save(&next)?;
                *st = next;
                // Sessions made before X72, or while the log was away,
                // get their records now.
                if !session_changes(&st, &mut log, now_ms(), &[]).is_empty() {
                    write_private(&path, &log)?;
                }
                log
            }
            None => {
                let mut log = Log::new(&new_log_name(member));
                diff(
                    &State::default(),
                    &st,
                    &mut log,
                    if lost { 0 } else { now_ms() },
                );
                write_private(&path, &log)?;
                log
            }
        };
        let mut log = log;
        if !self.team_sync_available() {
            log.hide(TEAM_SYNC_KINDS);
        }
        *self.account.lock().unwrap() = Some(Account {
            log,
            path,
            listener: None,
            applied: Vec::new(),
            view: Default::default(),
            purges: Default::default(),
        });
        Ok(())
    }

    /// The names of this member's log, now and before: no other member
    /// may send changes under them.
    pub fn account_names(&self) -> Vec<String> {
        self.with_log(|log| {
            log.former()
                .iter()
                .cloned()
                .chain([log.member().to_string()])
                .collect()
        })
    }

    /// The account this member shares, as its central host named it.
    pub fn central_account(&self) -> Option<String> {
        self.with_log(|log| log.account().map(String::from))
    }

    /// The account named before this member was linked anew, while its new
    /// central host has named none (X89).
    pub fn former_central_account(&self) -> Option<String> {
        self.with_log(|log| log.former_account().map(String::from))
    }

    /// Says whether this host is its account's central host: its link
    /// names no central host (X89). Only the central host writes the
    /// permissions that count from it alone, or acts as their referee. A
    /// permission set on it is written also when it has that value
    /// already: a member may keep another from a central host before it. The
    /// homes one gave itself while it was alone in its account count as none
    /// once it links to another (X127), so it notes how far they go.
    pub fn set_central_here(&self, here: bool) {
        let was = self.central_here.swap(here, std::sync::atomic::Ordering::SeqCst);
        let mut account = self.account.lock().unwrap();
        let Some(a) = account.as_mut().filter(|a| was && !here && members_in(&a.log).len() == 1 && a.log.changes_of(TEAMMATE_HOME).next().is_some()) else { return };
        let Some(me) = log_owner(a.log.member()).map(String::from) else { return };
        let mut log = a.log.clone();
        log.set(now_ms(), REFEREE, &me, "alone", json!(true));
        match write_private(&a.path, &log) {
            Ok(()) => a.log = log,
            Err(e) => tracing::warn!("this host's teammates will ask for their homes: {e:#}"),
        }
    }

    /// Whether team sync (X127) can be used on this host
    /// ([`crate::seams::team_sync_available`]).
    pub fn team_sync_available(&self) -> bool {
        !self.team_sync_locked.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Runs `f`, once, with where this host's log says each teammate runs,
    /// on a host team sync is locked on: the switch stays hidden, as off.
    pub(super) fn with_homes_on_log<T>(&self, f: impl FnOnce() -> T) -> T {
        let hide = |kinds| self.account.lock().unwrap().iter_mut().for_each(|a| a.log.hide(kinds));
        hide(&TEAM_SYNC_KINDS[..1]);
        let out = f();
        hide(TEAM_SYNC_KINDS);
        out
    }

    /// Tells the account that this host heard who the central host is, once
    /// for each taking over, while a teammate waits for its home (X127).
    pub(super) fn say_heard(&self) -> Result<()> {
        self.change_team(|now_log, log, me| {
            let since = took_over(now_log, permission_gate(now_log).map(|(_, r)| r)).and_then(since).cloned();
            let said = now_log.records_where(WORKER, |c| log_owner(&c.stamp.member) == Some(me)).remove(me).and_then(|mut r| r.remove(HEARD));
            Ok(since.filter(|s| said.as_ref() != Some(s)).map(|s| log.set(now_ms(), WORKER, me, HEARD, s)).into_iter().collect())
        })
    }

    fn central_here(&self) -> bool {
        self.central_here.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// Keeps the account its central host names, or none once it has no
    /// central host; true when that changed. A member linked anew keeps the
    /// account named before as its referee until its new central host
    /// names one, and what counted from it after that too (X89,
    /// [`kept_from_before`]); the central host referees itself.
    pub fn set_central_account(&self, account: Option<String>) -> bool {
        self.central_account_named(account, None)
    }

    /// [`Self::set_central_account`], as the central host names its account:
    /// `clocks` is the time then by this member's clock and by its own;
    /// none from an older one.
    pub fn central_account_named(&self, account: Option<String>, clocks: Option<(u64, u64)>) -> bool {
        self.account_named_at(now_ms(), account, clocks)
    }

    /// [`Self::central_account_named`], at wall time `now_ms`.
    fn account_named_at(&self, now_ms: u64, account: Option<String>, clocks: Option<(u64, u64)>) -> bool {
        let here = self.central_here();
        let mut guard = self.account.lock().unwrap();
        let Some(a) = guard.as_mut() else {
            return false;
        };
        let before = a.log.former_account().or(a.log.account()).map(String::from);
        let former = before.clone().filter(|_| account.is_none() && !here);
        let changed = a.log.account() != account.as_deref();
        if !changed && a.log.former_account() == former.as_deref() {
            return false;
        }
        let named = |former| {
            let mut log = a.log.clone();
            // What the central host before took over, or passed, is not asked
            // of the next: it may have been withdrawn since.
            if let Some(before) = a.log.account() {
                let open = |r: &&ChangeRef| a.log.get(&r.member, r.seq).is_some_and(|c| !taken_over(&a.log, c, before));
                log.set_asks(a.log.asks().iter().filter(open).cloned().collect());
            }
            let again = log.set_account(now_ms, account.clone());
            // Once for each name: one saved only at the next word put the
            // move right before.
            if let Some((mine, theirs)) = clocks.filter(|_| changed) {
                // Named again, it put the moves left right before.
                log.put_moves_right(if again { theirs } else { mine }, theirs);
            }
            log.set_former_account(former);
            log
        };
        let mut log = named(former);
        // Another host, or this one, took the place of the one before (X127):
        // one save writes that and the new name, so a stop leaves both or none.
        let new = account.as_deref().or(log_owner(a.log.member()).filter(|_| here)).filter(|_| self.team_sync_available());
        let replaced = before.as_deref().zip(new).filter(|(old, new)| old != new);
        let mut record: Vec<Change> = replaced.map(|(old, new)| log.set(now_ms, REFEREE, old, REPLACED_BY, json!(new))).into_iter().collect();
        if let Err(e) = write_private(&a.path, &log) {
            tracing::warn!("cannot save the account's name: {e:#}");
            // Made at the new central host's next word instead.
            (log, record) = (named(before), Vec::new());
        }
        a.log = log;
        drop(guard);
        if !record.is_empty() {
            self.account_changed(record);
        }
        // Named, its word counts from now on, and the one before's no more.
        if changed && self.central_account().is_some() {
            self.sync_team();
        }
        changed
    }

    /// Gives this member's name to the account, as the Mac calls itself,
    /// so the others can say which one made a workspace.
    pub fn name_member(&self, name: &str) {
        let changes = {
            let mut st = self.state.lock().unwrap();
            let mut account = self.account.lock().unwrap();
            let Some(a) = account.as_mut() else { return };
            let me = a.log.member().to_string();
            if a.log.records(MEMBER).get(&me).and_then(|r| r.get("name")) == Some(&json!(name)) {
                return;
            }
            let mut log = a.log.clone();
            let change = log.set(now_ms(), MEMBER, &me, "name", json!(name));
            let mut next = st.clone();
            lay_onto(&mut next, &log);
            if let Err(e) = write_private(&a.path, &log).and_then(|()| self.save(&next)) {
                tracing::warn!("cannot save this member's name: {e:#}");
                return;
            }
            a.log = log;
            *st = next;
            vec![change]
        };
        self.emit_workspaces();
        self.account_changed(changes);
    }

    /// The design systems and workspace designs of the account (X71), by
    /// record id; none without an account.
    pub fn design_records(&self) -> Map<String, Record> {
        self.with_log(|log| log.records(DESIGN))
    }

    /// Sets the fields of design record `id` that differ from `fields`, as
    /// this member's changes, and sends them on; true when one changed.
    pub fn set_design(&self, id: &str, fields: &[(&str, Value)]) -> bool {
        let changes = {
            let mut account = self.account.lock().unwrap();
            let Some(a) = account.as_mut() else { return false };
            if a.log.is_deleted(DESIGN, id) {
                return false;
            }
            let now = a.log.records(DESIGN).remove(id).unwrap_or_default();
            let mut log = a.log.clone();
            let changes: Vec<Change> = fields
                .iter()
                .filter(|(field, value)| now.get(*field) != Some(value))
                .map(|(field, value)| log.set(now_ms(), DESIGN, id, field, value.clone()))
                .collect();
            if changes.is_empty() {
                return false;
            }
            if let Err(e) = write_private(&a.path, &log) {
                tracing::warn!("cannot save a design's record: {e:#}");
                return false;
            }
            a.log = log;
            changes
        };
        self.account_changed(changes);
        true
    }

    /// Deletes design record `id` for good, and sends that on.
    pub fn delete_design(&self, id: &str) {
        let change = {
            let mut account = self.account.lock().unwrap();
            let Some(a) = account.as_mut() else { return };
            if a.log.is_deleted(DESIGN, id) {
                return;
            }
            let mut log = a.log.clone();
            let change = log.delete(now_ms(), DESIGN, id);
            if let Err(e) = write_private(&a.path, &log) {
                tracing::warn!("cannot save a design's removal: {e:#}");
                return;
            }
            a.log = log;
            change
        };
        self.account_changed(vec![change]);
    }

    /// Project `identity`'s copied files (X74): its patterns, whether they
    /// also go to cloud machines, and whether the patterns are the default
    /// because none were set.
    pub fn copied_files(&self, identity: &ProjectIdentity) -> (Vec<String>, bool, bool) {
        let record = identity_key(identity)
            .and_then(|key| self.with_log(|log| Some(permission_records(log, PROJECT_FILES).remove(&key)?)));
        let cloud = record.as_ref().and_then(|r| r.get("cloud")?.as_bool()).unwrap_or(false);
        // Only patterns X74 takes, whoever wrote them.
        let patterns: Option<Vec<String>> = record
            .as_ref()
            .and_then(|r| serde_json::from_value::<Vec<String>>(r.get("patterns")?.clone()).ok())
            .map(|p| p.into_iter().filter(|p| crate::copied_files::check_pattern(p).is_ok()).collect());
        match patterns {
            Some(p) => (p, cloud, false),
            None => (crate::copied_files::DEFAULT.iter().map(|s| s.to_string()).collect(), cloud, true),
        }
    }

    /// Sets project `identity`'s copied files (X74) as this member's change,
    /// and sends it on. Refuses a pattern that is not one `.gitignore` line
    /// inside the worktree, a project without a root, and a member without
    /// an account.
    pub fn set_copied_files(&self, identity: &ProjectIdentity, patterns: &[String], cloud: bool) -> Result<()> {
        for p in patterns {
            crate::copied_files::check_pattern(p)?;
        }
        let patterns: Vec<String> = patterns.iter().map(|p| p.trim().to_string()).collect();
        let key = identity_key(identity).context("a project without a git root keeps the default list")?;
        let changes = {
            let mut account = self.account.lock().unwrap();
            let a = account.as_mut().context("copied files are kept in the account: pair a Mac first")?;
            let now = permission_records(&a.log, PROJECT_FILES).remove(&key).unwrap_or_default();
            let mut log = a.log.clone();
            let changes: Vec<Change> = [("patterns", json!(patterns)), ("cloud", json!(cloud))]
                .into_iter()
                .filter(|(field, value)| self.central_here() || now.get(*field) != Some(value))
                .map(|(field, value)| log.set(now_ms(), PROJECT_FILES, &key, field, value))
                .collect();
            if changes.is_empty() {
                return Ok(());
            }
            ask(&mut log, &changes);
            write_private(&a.path, &log)?;
            a.log = log;
            changes
        };
        self.account_changed(changes);
        Ok(())
    }

    /// Every member's worker settings (X89), by worker id.
    pub fn worker_settings(&self) -> Map<String, WorkerSettings> {
        self.with_log(|log| {
            permission_records(log, WORKER)
                .into_iter()
                .map(|(id, r)| {
                    let settings = WorkerSettings {
                        heavy: r.get("heavy").and_then(Value::as_bool),
                        slots: r.get("slots").and_then(Value::as_u64).map(|n| n as u32),
                    };
                    (id, settings)
                })
                .collect()
        })
    }

    /// Sets member `worker`'s settings as this member's change (X89), and
    /// sends it on. A field given as `None` stays as it is.
    pub fn set_worker_settings(&self, worker: &str, set: WorkerSettings) -> Result<()> {
        self.change_worker_settings(worker, set, false)
    }

    /// Writes `worker`'s settings, as it kept them before X89, with the
    /// oldest stamp: only the fields the account has no value for, and
    /// giving way to any change another member made (X89).
    pub fn seed_worker_settings(&self, worker: &str, set: WorkerSettings) -> Result<()> {
        self.change_worker_settings(worker, set, true)
    }

    fn change_worker_settings(&self, worker: &str, set: WorkerSettings, oldest: bool) -> Result<()> {
        let changes = {
            let mut account = self.account.lock().unwrap();
            let a = account.as_mut().context("worker settings are kept in the account: pair a Mac first")?;
            let now = permission_records(&a.log, WORKER).remove(worker).unwrap_or_default();
            // Its own it also takes from the account by itself, at its start.
            let again = self.central_here() && log_owner(a.log.member()) != Some(worker);
            let mut log = a.log.clone();
            let fields = [("heavy", set.heavy.map(|h| json!(h))), ("slots", set.slots.map(|n| json!(n)))];
            let changes: Vec<Change> = fields
                .into_iter()
                .filter_map(|(field, value)| Some((field, value?)))
                .filter(|(field, value)| {
                    if oldest {
                        !now.contains_key(*field)
                    } else {
                        again || now.get(*field) != Some(value)
                    }
                })
                .map(|(field, value)| {
                    if oldest {
                        log.set_oldest(WORKER, worker, field, value)
                    } else {
                        log.set(now_ms(), WORKER, worker, field, value)
                    }
                })
                .collect();
            if changes.is_empty() {
                return Ok(());
            }
            write_private(&a.path, &log)?;
            a.log = log;
            changes
        };
        self.account_changed(changes);
        Ok(())
    }

    /// Project `identity`'s approved heavy commands and `env` names (X89),
    /// approved once for every member; none until approved.
    pub fn heavy_approval(&self, identity: &ProjectIdentity) -> Option<(Vec<String>, Vec<String>)> {
        let key = identity_key(identity)?;
        let r = self.with_log(|log| permission_records(log, HEAVY_APPROVAL).remove(&key))?;
        let lists = r.get(APPROVED)?;
        let list = |f: &str| serde_json::from_value::<Vec<String>>(lists.get(f)?.clone()).ok();
        Some((list("commands")?, list("env")?))
    }

    /// Approves project `identity`'s `commands` and `env` names for every
    /// member (X89), as this member's change, and sends it on. Both lists
    /// are one field, so two approvals made apart never mix: the later one
    /// stands whole.
    pub fn set_heavy_approval(&self, identity: &ProjectIdentity, commands: &[String], env: &[String]) -> Result<()> {
        self.change_heavy_approval(identity, commands, env, false)
    }

    /// Writes an approval a member kept before X89, with the oldest stamp,
    /// when the account has none for the project: any approval made on a
    /// member wins over it.
    pub fn seed_heavy_approval(&self, identity: &ProjectIdentity, commands: &[String], env: &[String]) -> Result<()> {
        self.change_heavy_approval(identity, commands, env, true)
    }

    fn change_heavy_approval(&self, identity: &ProjectIdentity, commands: &[String], env: &[String], oldest: bool) -> Result<()> {
        let key = identity_key(identity).context("a project without a git root cannot be approved")?;
        let changes = {
            let mut account = self.account.lock().unwrap();
            let a = account.as_mut().context("approvals are kept in the account")?;
            let now = permission_records(&a.log, HEAVY_APPROVAL).remove(&key);
            if oldest && now.is_some() {
                return Ok(());
            }
            let now = now.unwrap_or_default();
            let mut log = a.log.clone();
            let value = json!({ "commands": commands, "env": env });
            let changes: Vec<Change> = [(APPROVED, value)]
                .into_iter()
                .filter(|(field, value)| oldest || self.central_here() || now.get(*field) != Some(value))
                .map(|(field, value)| {
                    if oldest {
                        log.set_oldest(HEAVY_APPROVAL, &key, field, value)
                    } else {
                        log.set(now_ms(), HEAVY_APPROVAL, &key, field, value)
                    }
                })
                .collect();
            if changes.is_empty() {
                return Ok(());
            }
            ask(&mut log, &changes);
            write_private(&a.path, &log)?;
            a.log = log;
            changes
        };
        self.account_changed(changes);
        Ok(())
    }

    /// Whether workspace `workspace`'s team files go between the account's
    /// Macs (X142): only as the central host set it.
    pub fn team_files_enabled(&self, workspace: &str) -> bool {
        self.with_log(|log| team_files_enabled_in(log, workspace))
    }

    /// Whether the central host turned workspace `workspace`'s team files
    /// off after they were on (X142 12): one never turned on has no record.
    pub fn team_files_turned_off(&self, workspace: &str) -> bool {
        self.with_log(|log| permission_records(log, TEAM_FILES).get(workspace).and_then(|r| r.get("enabled")) == Some(&Value::Bool(false)))
    }

    /// Whether synced folders of `kind` go between the account's Macs for
    /// workspace `workspace`: as the central host set the kind's own switch.
    pub fn folder_on(&self, kind: &crate::synced_store::FolderKind, workspace: &str) -> bool {
        match kind.switch {
            crate::synced_store::Switch::TeamFiles => self.team_files_enabled(workspace),
            crate::synced_store::Switch::TeamSync => self.team_sync_enabled(workspace),
        }
    }

    /// The kind of synced folder called `name`: a team's is none this host
    /// knows while team sync is locked (X127).
    pub fn folder_kind(&self, name: &str) -> Option<&'static crate::synced_store::FolderKind> {
        crate::synced_store::kind(name).filter(|k| k.switch != crate::synced_store::Switch::TeamSync || self.team_sync_available())
    }

    /// Whether the central host turned the switch of `kind` off for
    /// workspace `workspace` after it was on (X142 12).
    pub fn folder_turned_off(&self, kind: &crate::synced_store::FolderKind, workspace: &str) -> bool {
        match kind.switch {
            crate::synced_store::Switch::TeamFiles => self.team_files_turned_off(workspace),
            crate::synced_store::Switch::TeamSync => self.with_log(|log| permission_records(log, TEAM_SYNC).get(workspace).and_then(|r| r.get("enabled")) == Some(&Value::Bool(false))),
        }
    }

    /// Turns workspace `workspace`'s team files on or off for the whole
    /// account (X142). Only the central host does: off is `enabled: false`,
    /// never a delete, so it can be turned on again.
    pub fn set_team_files(&self, workspace: &str, enabled: bool) -> Result<()> {
        let changes = {
            let mut account = self.account.lock().unwrap();
            let a = account.as_mut().context("team files are kept in the account")?;
            log_owner(a.log.member()).context("this Mac is in no account")?;
            if !self.central_here() {
                bail!("only the central host turns team files on or off");
            }
            if team_files_enabled_in(&a.log, workspace) == enabled {
                return Ok(());
            }
            let mut log = a.log.clone();
            let changes = vec![log.set(now_ms(), TEAM_FILES, workspace, "enabled", json!(enabled))];
            write_private(&a.path, &log)?;
            a.log = log;
            changes
        };
        self.account_changed(changes);
        Ok(())
    }

    /// Whether workspace `workspace`'s team is the same on every host
    /// (X127): only as the central host set it.
    pub fn team_sync_enabled(&self, workspace: &str) -> bool {
        self.with_log(|log| team_sync_enabled_in(log, workspace))
    }

    /// Turns team sync on or off for workspace `workspace`, for the whole
    /// account (X127). Only the central host does: off is `enabled: false`,
    /// never a delete, so it can be turned on again.
    pub fn set_team_sync(&self, workspace: &str, enabled: bool) -> Result<()> {
        if !self.team_sync_available() {
            // It is off already, whatever the log says.
            return if enabled { bail!(TEAM_SYNC_LOCKED) } else { Ok(()) };
        }
        let changes = {
            let mut account = self.account.lock().unwrap();
            let a = account.as_mut().context("team sync is kept in the account")?;
            let me = log_owner(a.log.member()).context("this Mac is in no account")?;
            // Also while a link to a central host waits for it to name this one.
            if !self.central_here() || referee_of(&a.log) != Some(me) {
                bail!("only the central host turns team sync on or off");
            }
            if team_sync_enabled_in(&a.log, workspace) == enabled {
                return Ok(());
            }
            let mut log = a.log.clone();
            let changes = vec![log.set(now_ms(), TEAM_SYNC, workspace, "enabled", json!(enabled))];
            write_private(&a.path, &log)?;
            a.log = log;
            changes
        };
        self.account_changed(changes);
        // This host's own teammates go on the log first (X127).
        self.sync_team();
        Ok(())
    }

    /// Removes a synced folder's file from every Mac for good (X142, Edgar
    /// a9): `path` in the folder of `kind` in `workspace`, or the whole
    /// folder with no path, every version up to `through`. Only the central
    /// host does, and only of a path the folder may hold, exactly as it
    /// holds it. The record is never deleted; a later purge of the same
    /// path replaces it only when it reaches further. Refused while the
    /// folder's switch is off (X142 12): a purge is of what went to other
    /// hosts. A team folder (X127) is purged a file at a time.
    pub fn purge_folder(&self, kind: &str, workspace: &str, path: Option<&str>, through: Stamp) -> Result<()> {
        let Some(folder) = self.folder_kind(kind).filter(|_| !workspace.is_empty()) else {
            bail!("no synced folder {kind} in workspace {workspace:?}");
        };
        let team = folder.switch == crate::synced_store::Switch::TeamSync;
        // A teammate let go keeps its folder on every host (X127): a team
        // folder goes a file at a time, such as a secret in a day log.
        if team && path.is_none() {
            bail!("a team folder is purged a file at a time");
        }
        // The wiki's pages, never its copies set aside; any file of a team
        // folder's list, its copies set aside included.
        let held = |path: &str| if team { (folder.is_file)(path) } else { crate::team_memory::is_wiki_path(path) };
        if let Some(path) = path
            && !held(path)
        {
            // No path in the words: a refusal is logged (purge logs carry the hash only).
            bail!("{}", if team { "that is no file of the team folder" } else { "that is no page of the wiki" });
        }
        let purge = match path {
            Some(path) => Purge::new(kind, workspace, path, through),
            None => Purge::folder(kind, workspace, through),
        };
        let changes = {
            let mut account = self.account.lock().unwrap();
            let a = account.as_mut().context("purges are kept in the account")?;
            log_owner(a.log.member()).context("this Mac is in no account")?;
            if !self.central_here() {
                bail!("only the central host purges a synced folder");
            }
            // The app's words for it too. Never "turn it on first": that
            // would send the page to every host before it is purged.
            let on = if team { team_sync_enabled_in(&a.log, workspace) } else { team_files_enabled_in(&a.log, workspace) };
            if !on {
                bail!("Purge works only while {} sync is on", if team { "team" } else { "wiki" });
            }
            let id = crate::hash::hex(&purge.hash);
            let reached = folder_purges_in(&a.log).into_iter().any(|p| p.hash == purge.hash && p.through >= purge.through);
            if reached {
                return Ok(());
            }
            let mut log = a.log.clone();
            let changes = vec![log.set(now_ms(), FOLDER_PURGE, &id, "through", json!(purge.through))];
            write_private(&a.path, &log)?;
            a.log = log;
            changes
        };
        self.account_changed(changes);
        Ok(())
    }

    /// A synced folder's members, every log the account holds, this
    /// member's own included; and of them, the one `worker` (a linked
    /// worker's id) made its latest change under: the name its offers are
    /// taken as (X142 6c). `None` for a worker the account never heard.
    pub fn folder_members(&self, worker: &str) -> Option<(BTreeSet<String>, String)> {
        self.with_log(|log| {
            let version = log.version();
            // Never one of this host's own logs.
            let own: Vec<&str> = log.former().iter().map(String::as_str).chain([log.member()]).collect();
            let from = version
                .iter()
                .filter(|(name, _)| log_owner(name) == Some(worker) && !own.contains(&name.as_str()))
                .filter_map(|(name, seq)| Some((log.get(name, *seq)?.stamp.clone(), name.clone())))
                .max()
                .map(|(_, name)| name)?;
            let members = version.into_keys().chain([log.member().to_string()]).collect();
            Some((members, from))
        })
    }

    /// Who writes what in the account's synced folders (X127), as this
    /// host knows it: itself, the central host, and each teammate's home
    /// now and every host the central host ever named its home, a move's
    /// old home included, and the teammates let go. No home is known
    /// before the central host referees.
    pub fn folder_authors(&self) -> crate::synced_store::Authors {
        self.with_log(|log| {
            let me = log_owner(log.member()).unwrap_or_default().to_string();
            let central = referee_of(log).map_or_else(|| me.clone(), str::to_string);
            let referee = permission_gate(log).map(|(_, referee)| referee);
            let home = teammate_homes(log, referee).into_iter().map(|(id, (host, _))| (id, host)).collect();
            let mut ever: Map<String, BTreeSet<String>> = Map::new();
            let members = members_in(log);
            for c in log.changes_of(TEAMMATE_HOME).filter(|c| referee.is_some() && log_owner(&c.stamp.member) == referee) {
                if let ChangeOp::Set { field, value } = &c.op
                    && field == "host"
                    && let Some(host) = value.as_str().filter(|h| members.contains(*h))
                {
                    ever.entry(c.id.clone()).or_default().insert(host.to_string());
                }
            }
            // A let-go is a delete, final on every host (X127).
            let gone = log.changes_of(TEAMMATE).filter(|c| c.op == ChangeOp::Delete).map(|c| c.id.clone()).collect();
            crate::synced_store::Authors { me, central, home, ever, gone }
        })
    }

    /// Whether this host is its account's central host (X127): its link
    /// names no central host, it shares an account, and no other host is
    /// named its centre. A host linked to a central host that has not named
    /// it yet is none.
    pub fn is_central_host(&self) -> bool {
        self.central_here() && self.with_log(|log| log_owner(log.member()).is_some_and(|me| referee_of(log) == Some(me)))
    }

    /// The account's logs, each a member of a synced folder, and this
    /// host's own, under which its own wiki is offered (X142 6c-central).
    pub fn folder_logs(&self) -> Option<(BTreeSet<String>, String)> {
        self.with_log(|log| {
            let me = log.member().to_string();
            Some((log.version().into_keys().chain([me.clone()]).collect(), me))
        })
    }

    /// A fork of the account's clock, for stamps made off its lock (a
    /// synced folder's offer, X142); [`Self::clock_join`] takes it back.
    pub fn clock_fork(&self) -> Option<crate::account::Log> {
        self.with_log(|log| Some(log.clock_fork()))
    }

    /// Takes back what a [`Self::clock_fork`] stamped or saw.
    pub fn clock_join(&self, fork: &crate::account::Log) {
        if let Some(a) = self.account.lock().unwrap().as_mut() {
            a.log.clock_join(fork);
        }
    }

    /// The account's purges as one map by hash, built once per log.
    pub fn folder_purges(&self) -> Arc<Purges> {
        self.with_account(|a| {
            let mut cached = a.purges.lock().unwrap();
            match &*cached {
                Some((rev, purges)) if *rev == a.log.rev() => purges.clone(),
                _ => {
                    let purges = Arc::new(Purges::new(folder_purges_in(&a.log)));
                    *cached = Some((a.log.rev(), purges.clone()));
                    purges
                }
            }
        })
    }

    /// Whether `command` is approved as project `identity`'s setup on every
    /// member (X60): only once the central host made the approval its own.
    pub fn setup_approved(&self, identity: &ProjectIdentity, command: &str) -> bool {
        let Some(key) = identity_key(identity) else { return false };
        self.with_log(|log| setup_approved_in(log, &key, command))
    }

    /// Approves `command`, exactly, as project `identity`'s setup on every
    /// member (X60), as this member's change made for its app, which it
    /// asks its central host to make its own. Nothing is written while the
    /// approval counts already.
    pub fn approve_setup(&self, identity: &ProjectIdentity, command: &str) -> Result<()> {
        let key = identity_key(identity).context("a project without a git root cannot be approved")?;
        if command.trim().is_empty() {
            bail!("there is no setup command to approve");
        }
        let changes = {
            let mut account = self.account.lock().unwrap();
            let a = account.as_mut().context("approvals are kept in the account")?;
            if setup_approved_in(&a.log, &key, command) {
                return Ok(());
            }
            let mut log = a.log.clone();
            let changes = vec![log.set(now_ms(), SETUP_APPROVAL, &key, command, json!(true))];
            ask(&mut log, &changes);
            write_private(&a.path, &log)?;
            a.log = log;
            changes
        };
        self.account_changed(changes);
        Ok(())
    }

    /// Every member's setups as the account holds them (X60, X62), by
    /// record id (`<worker id>|<project identity>|<command>`). What a setup
    /// is like there counts only from the member the id names; the answers
    /// of other members' apps, `skip` and `again`, from any member.
    pub fn setup_records(&self) -> Map<String, Record> {
        self.with_log(setup_records_in)
    }

    /// Sets `fields` of setup record `id`, those that differ from what the
    /// account holds, as this member's changes, and sends them on.
    pub fn set_setup_record(&self, id: &str, fields: Record) -> Result<()> {
        let changes = {
            let mut account = self.account.lock().unwrap();
            let a = account.as_mut().context("setups are kept in the account")?;
            let now = setup_records_in(&a.log).remove(id).unwrap_or_default();
            let mut log = a.log.clone();
            let at = now_ms();
            let changes: Vec<Change> = fields
                .into_iter()
                .filter(|(field, value)| now.get(field) != Some(value))
                .map(|(field, value)| log.set(at, SETUP, id, &field, value))
                .collect();
            if changes.is_empty() {
                return Ok(());
            }
            write_private(&a.path, &log)?;
            a.log = log;
            changes
        };
        self.account_changed(changes);
        Ok(())
    }

    /// What a new Claude session starts with (X122); nothing set without
    /// an account.
    pub fn claude_defaults(&self) -> moonlet_proto::types::ClaudeDefaults {
        self.with_log(claude_defaults_in)
    }

    /// Sets the fields `set` gives as this member's changes (X122), sends
    /// them on, and returns the whole. A field given as `None`, or on a
    /// member with the value it has, stays as it is; one that does not fit
    /// is refused, and nothing is set.
    pub fn set_claude_defaults(&self, set: &moonlet_proto::types::ClaudeDefaults) -> Result<moonlet_proto::types::ClaudeDefaults> {
        let given = [("model", &set.model), ("effort", &set.effort), ("mode", &set.mode)];
        for (field, value) in given {
            if let Some(v) = value
                && !claude_default_fits(field, v)
            {
                bail!("{v:?} cannot be the default {field} of a new session");
            }
        }
        let (changes, now) = {
            let mut account = self.account.lock().unwrap();
            let a = account.as_mut().context("the defaults of a new session are kept in the account")?;
            let had = claude_defaults_in(&a.log);
            let mut log = a.log.clone();
            let changes: Vec<Change> = given
                .into_iter()
                .zip([&had.model, &had.effort, &had.mode])
                .filter(|((_, value), had)| value.is_some() && (self.central_here() || value != had))
                .map(|((field, value), _)| log.set(now_ms(), CLAUDE_DEFAULTS, NEW_SESSION, field, json!(value)))
                .collect();
            if changes.is_empty() {
                return Ok(had);
            }
            // The mode, set for this member's app, is asked of the central
            // host, which makes it every member's.
            let mode: Vec<Change> = changes.iter().filter(|c| matches!(&c.op, ChangeOp::Set { field, .. } if field == "mode")).cloned().collect();
            if !mode.is_empty() {
                ask(&mut log, &mode);
            }
            write_private(&a.path, &log)?;
            let now = claude_defaults_in(&log);
            a.log = log;
            (changes, now)
        };
        self.account_changed(changes);
        Ok(now)
    }

    /// The team as the account log holds it (X127, [`team_in`]).
    pub fn team_on_log(&self) -> TeamOnLog {
        self.with_log(team_in)
    }

    /// Hires teammate `id` on the account log (X127): its `teammate` fields
    /// and what it may reach and spend, `access`, in one batch, with its
    /// hire's time and this host as its home. A hire without limits gets
    /// 4 sessions and $20 a day, and one without projects every project,
    /// as [`crate::team::Team::hire`] gives. A field set here by itself, or
    /// a value that does not fit, is refused, and nothing is set.
    pub fn hire_on_log(&self, id: &str, teammate: &serde_json::Map<String, Value>, access: &serde_json::Map<String, Value>) -> Result<()> {
        let mut plain = team_changes(TEAMMATE, teammate, &["hired_at", "paused_at"])?;
        let mut reach = team_changes(TEAMMATE_ACCESS, access, &[HOME, "resumed_at"])?;
        for f in ["workspace", "name", "role"] {
            if !plain.iter().any(|(k, _)| k == f) {
                bail!("a teammate needs a {f}");
            }
        }
        let has = |l: &[(String, Value)], f: &str| l.iter().any(|(k, _)| k == f);
        if !has(&reach, "max_sessions") {
            reach.push(("max_sessions".into(), json!(crate::team::HIRED_MAX_SESSIONS)));
        }
        if !has(&reach, "spend_per_day") {
            reach.push(("spend_per_day".into(), json!(crate::team::HIRED_SPEND_PER_DAY)));
        }
        if !has(&reach, "all_projects") {
            let none = reach.iter().find(|(k, _)| k == "projects").is_none_or(|(_, v)| v.as_array().is_some_and(Vec::is_empty));
            reach.push(("all_projects".into(), json!(none)));
        }
        self.change_team(|now_log, log, me| {
            if id.is_empty() || now_log.first_change(TEAMMATE, id).is_some() {
                bail!("teammate {id:?} is on the account already");
            }
            let workspace = plain.iter().find(|(k, _)| k == "workspace").map(|(_, v)| v.clone()).unwrap_or_default();
            if let Some((_, boss)) = plain.iter().find(|(k, _)| k == "reports_to") {
                check_manager(&team_in(now_log), id, workspace.as_str().unwrap_or_default(), boss)?;
            }
            let now = now_ms();
            plain.push(("hired_at".into(), json!(now)));
            reach.push((HOME.into(), json!(me)));
            let mut changes: Vec<Change> = plain.drain(..).map(|(f, v)| log.set(now, TEAMMATE, id, &f, v)).collect();
            changes.extend(reach.drain(..).map(|(f, v)| log.set(now, TEAMMATE_ACCESS, id, &f, v)));
            Ok(changes)
        })
    }

    /// Changes teammate `id`'s `fields` on the account log (X127), each
    /// into its record. Its workspace is fixed at its hire; what it may
    /// reach and spend changes only on its home and the central host. A
    /// field set by a step of its own, or a value that does not fit, is
    /// refused, and nothing is set. One with the value that counts stays
    /// as it is.
    pub fn update_teammate_on_log(&self, id: &str, fields: &serde_json::Map<String, Value>) -> Result<()> {
        self.update_on_log(id, fields, None, None)
    }

    /// Changes teammate `id` on the account log as one edit of the app does
    /// (X127, X132), in one batch: its `fields` as
    /// [`Self::update_teammate_on_log`] sets them, a pause or a resume as
    /// [`Self::pause_on_log`] and [`Self::resume_on_log`] do, and its
    /// `routines`: the whole list as an app sends it, or one routine
    /// edited by its id ([`RoutinesEdit`]) against those the log holds
    /// then. Either goes on the log as a diff against those the log holds:
    /// a new one (an empty id, or one the log does not hold for it) gets
    /// [`new_routine_id`], a changed one gets the fields that changed, and
    /// one left out is deleted. Its `since` moves as
    /// [`crate::routines::clean`] moves it. When one part is refused,
    /// nothing is set.
    pub fn update_on_log(&self, id: &str, fields: &serde_json::Map<String, Value>, paused: Option<bool>, routines: Option<RoutinesEdit>) -> Result<()> {
        if fields.contains_key("workspace") {
            bail!("a teammate's workspace is fixed at its hire");
        }
        let fixed = ["hired_at", "paused_at", HOME, "resumed_at"];
        let (plain, reach): (serde_json::Map<String, Value>, serde_json::Map<String, Value>) =
            fields.clone().into_iter().partition(|(f, _)| TEAMMATE_FIELDS.contains(&f.as_str()));
        let fields = (team_changes(TEAMMATE, &plain, &fixed)?, team_changes(TEAMMATE_ACCESS, &reach, &fixed)?);
        let here = self.central_here();
        self.change_team(|now_log, log, me| {
            let mut changes = fields_changed(now_log, log, me, here, id, fields)?;
            match paused {
                Some(true) => changes.extend(paused_now(now_log, log, id)?),
                Some(false) => changes.extend(resumed_now(now_log, log, me, here, id)?),
                None => {}
            }
            if let Some(given) = routines {
                changes.extend(routines_changed(now_log, log, id, given)?);
            }
            Ok(changes)
        })
    }

    /// Moves teammate `id`'s home to member `to` (X127), as this host, the
    /// central host, does at the user's choice: from home number `epoch`,
    /// the one the user saw, to one no home had, at least 2, so a moved home
    /// never reads as a first one. What the teammate may reach and spend,
    /// as it counts now, goes with the move as this host's own changes:
    /// from then on only the new home's and this host's count, so what the
    /// old home set is kept. Refused off the central host (on one linked
    /// anew too, while its new central host has not answered), before it
    /// referees, for a team not synced, for a worker that owns no log in
    /// the account (a cloud machine never does, X63), and, as
    /// [`crate::team::StaleHome`], from a number that is no longer its
    /// home's. A move to its home is nothing.
    /// One that waits for a home gets it with team sync off or without a word
    /// too, and what [`access_on`] gives. A pause stays.
    pub fn move_home(&self, id: &str, to: &str, epoch: u64) -> Result<()> {
        let here = self.central_here();
        self.change_team(|now_log, log, me| {
            if !here || referee_of(now_log) != Some(me) {
                bail!("only the central host moves a teammate's home");
            }
            if !refereed_by(now_log, me) {
                bail!("the central host does not referee the account yet");
            }
            let team = team_in(now_log);
            let t = team.teammates.iter().find(|t| t.id == id).with_context(|| format!("no teammate {id}"))?;
            // Asked for by two hosts at once: the first one has it.
            if let Some(home) = t.home.as_ref().filter(|_| epoch == 0) {
                return if home == to { Ok(Vec::new()) } else { Err(anyhow::anyhow!("{} is already given to {}", t.name, names_in(now_log).get(home).unwrap_or(home))) };
            }
            if t.waits.is_none() && !team_sync_enabled_in(now_log, &t.workspace) {
                bail!("{}'s team is not synced, so it runs on the host that has it", t.name);
            }
            if !members_in(now_log).contains(to) {
                bail!("{to} is not a Mac of this account");
            }
            if t.home_epoch != epoch {
                return Err(crate::team::StaleHome(t.name.clone()).into());
            }
            if t.home.as_deref() == Some(to) {
                return Ok(Vec::new());
            }
            let now = now_ms();
            let access = match t.waits {
                Some(_) => access_on(now_log, id, Some(to), Some(me)),
                None => {
                    // One with no home yet has what its new one set.
                    let own = |c: &Change| log_owner(&c.stamp.member) == Some(to);
                    let mut all = if t.home.is_some() { permission_records(now_log, TEAMMATE_ACCESS) } else { now_log.records_where(TEAMMATE_ACCESS, own) };
                    let counts = all.remove(id).unwrap_or_default();
                    narrower_access(&counts, &counts).into_iter().chain(counts).collect()
                }
            };
            let mut changes: Vec<Change> = access
                .into_iter()
                .filter(|(field, _)| field != HOME)
                .filter_map(|(field, value)| Some((team_value(TEAMMATE_ACCESS, &field, &value)?, field)))
                .map(|(value, field)| log.set(now, TEAMMATE_ACCESS, id, &field, value))
                .collect();
            // A resume the new home made before counts no more.
            changes.extend(t.paused.then(|| log.set(now, TEAMMATE, id, "paused_at", json!(now))));
            // One the user chose among several claims has none fixed yet.
            let fixed = now_log.records_where(TEAMMATE_HOME, |c| log_owner(&c.stamp.member) == Some(me)).get(id).is_some_and(|r| r.contains_key("workspace"));
            changes.extend(home_changes(log, now, id, to, last_home_number(now_log, id).max(1) + 1, (!fixed).then(|| json!(t.workspace))));
            Ok(changes)
        })
    }

    /// Pauses teammate `id` on the account log (X127): any member does.
    pub fn pause_on_log(&self, id: &str) -> Result<()> {
        self.change_team(|now_log, log, _| paused_now(now_log, log, id))
    }

    /// Resumes teammate `id` on the account log (X127). That turns its
    /// spending back on, so only its home and the central host do.
    pub fn resume_on_log(&self, id: &str) -> Result<()> {
        let here = self.central_here();
        self.change_team(|now_log, log, me| resumed_now(now_log, log, me, here, id))
    }

    /// Lets teammate `id` go on the account log (X127): a delete, final on
    /// every member. Its access and routines are then no longer listed.
    pub fn let_go_on_log(&self, id: &str) -> Result<()> {
        self.change_team(|now_log, log, _| {
            if now_log.is_deleted(TEAMMATE, id) {
                return Ok(Vec::new());
            }
            if now_log.first_change(TEAMMATE, id).is_none() {
                bail!("no teammate {id}");
            }
            Ok(vec![log.delete(now_ms(), TEAMMATE, id)])
        })
    }

    /// Whether the account log says anything of teammate `id`.
    pub(super) fn on_account(&self, id: &str) -> bool {
        self.with_log(|log| log.first_change(TEAMMATE, id).is_some())
    }

    /// Whether the account log says teammate `id` was let go.
    pub(super) fn let_go_on_account(&self, id: &str) -> bool {
        self.with_log(|log| log.is_deleted(TEAMMATE, id))
    }

    /// Sets routine `id`'s `fields` on the account log (X132), making it
    /// when it is new: then it needs its teammate, a name, a when and a
    /// text, and its teammate has fewer than
    /// [`crate::routines::ROUTINES_MAX`]. Its teammate is fixed once made.
    /// Its `since` moves to now when it is new or its timing or switch
    /// changes, as [`crate::routines::clean`] does. A value that does not
    /// fit is refused, and nothing is set.
    pub fn set_routine_on_log(&self, id: &str, fields: &serde_json::Map<String, Value>) -> Result<()> {
        let mut given = team_changes(ROUTINE, fields, &["since"])?;
        self.change_team(|now_log, log, _| {
            if now_log.is_deleted(ROUTINE, id) {
                bail!("routine {id} was deleted");
            }
            let first = first_values(now_log, ROUTINE, "teammate").get(id).and_then(|(_, v)| v.as_str()).map(String::from);
            let named = given.iter().find(|(k, _)| k == "teammate").and_then(|(_, v)| v.as_str()).map(String::from);
            let teammate = match (&first, &named) {
                (Some(f), Some(n)) if f != n => bail!("a routine stays with the teammate it was made for"),
                (Some(f), _) => f.clone(),
                (None, Some(n)) => n.clone(),
                (None, None) => bail!("a routine needs its teammate"),
            };
            let team = team_in(now_log);
            let t = team.teammates.iter().find(|t| t.id == teammate).with_context(|| format!("no teammate {teammate}"))?;
            let new = first.is_none();
            if new {
                for f in ["name", "when", "text"] {
                    if !given.iter().any(|(k, _)| k == f) {
                        bail!("a routine needs a {f}");
                    }
                }
                if t.routines.len() >= crate::routines::ROUTINES_MAX || team.routines_cut.contains(&t.id) {
                    bail!("a teammate has {} routines at most", crate::routines::ROUTINES_MAX);
                }
            }
            let now = now_ms();
            let counts = now_log.records(ROUTINE).remove(id).unwrap_or_default();
            let timing = given.iter().any(|(k, v)| ["when", "working_days", "on"].contains(&k.as_str()) && counted(ROUTINE, &counts, k) != Some(v.clone()));
            if new || timing {
                given.push(("since".into(), json!(now)));
            }
            Ok(set_changed_team(now_log, log, now, ROUTINE, id, std::mem::take(&mut given)))
        })
    }

    /// Deletes routine `id` from the account log (X132), final on every
    /// member.
    pub fn delete_routine_on_log(&self, id: &str) -> Result<()> {
        self.change_team(|now_log, log, _| {
            if now_log.is_deleted(ROUTINE, id) {
                return Ok(Vec::new());
            }
            if now_log.first_change(ROUTINE, id).is_none() {
                bail!("no routine {id}");
            }
            Ok(vec![log.delete(now_ms(), ROUTINE, id)])
        })
    }

    /// The workspaces the central host turned team sync on for (X127), and
    /// this host's worker id. None without an account.
    pub(super) fn team_sync_on(&self) -> Option<(BTreeSet<String>, String)> {
        self.with_account(|a| {
            let me = log_owner(a.log.member())?.to_string();
            let on = permission_records(&a.log, TEAM_SYNC).into_iter().filter(|(_, r)| r.get("enabled") == Some(&Value::Bool(true))).map(|(ws, _)| ws).collect();
            Some((on, me))
        })
    }

    /// Brings this host's own teammates `own` onto the log as team sync
    /// turns on for their workspace (X127), each with the identity keys of
    /// its projects, in one batch. A teammate the log has never held is
    /// written whole, with this host as its home and its hire's time,
    /// pause and routines as they are. One this host was the home of gets each
    /// value, pause and routine changed or deleted here since it was last
    /// taken from the log ([`crate::team::Kept`]), or of which an older
    /// change counts there now, as under another central host; never one
    /// changed there since team sync was turned on last, but for a pause and
    /// narrower access, and no access once its home is another host. Each is
    /// dated as made before this host heard of the switch ([`brought_at`]).
    /// Its project keys this host has no project
    /// for (`known` holds those it has) stay. A teammate let go is left as the log
    /// holds it. A value that does not fit is left out, and a teammate or
    /// a routine without what it needs is not written.
    /// Gives what it wrote.
    pub(super) fn bring_team_on_log(&self, own: &[super::team_sync::OwnTeammate], known: &BTreeSet<String>) -> Result<Vec<Change>> {
        let mut wrote = Vec::new();
        self.change_team(|now_log, log, me| {
            let now = now_ms();
            let team = team_in(now_log);
            let switches = latest_where(now_log, TEAM_SYNC, counting(now_log, TEAM_SYNC)).0;
            let member = log.member().to_string();
            let mut changes = Vec::new();
            for (t, keys, kept, left) in own {
                let held = team.teammates.iter().find(|h| h.id == t.id);
                if now_log.first_change(TEAMMATE, &t.id).is_none() {
                    let plain = fitting(TEAMMATE, &t.name, plain_of(t).into_iter().chain([("workspace", json!(t.workspace)), ("hired_at", json!(t.hired_at))]));
                    if ["workspace", "name", "role"].iter().any(|f| !plain.iter().any(|(k, _)| k == f)) {
                        tracing::warn!("{} is not on the account: its name or role does not fit", t.name);
                        continue;
                    }
                    changes.extend(plain.into_iter().map(|(f, v)| log.set(now, TEAMMATE, &t.id, &f, v)));
                    if t.paused {
                        changes.push(log.set(now, TEAMMATE, &t.id, "paused_at", json!(now)));
                    }
                    let access = fitting(TEAMMATE_ACCESS, &t.name, access_of(t, keys.clone()).into_iter().chain([(HOME, json!(me))]));
                    changes.extend(access.into_iter().map(|(f, v)| log.set(now, TEAMMATE_ACCESS, &t.id, &f, v)));
                    for r in &t.routines {
                        let fields = fitting(ROUTINE, &r.name, routine_of(r).into_iter().chain([("teammate", json!(t.id)), ("since", json!(r.since))]));
                        if ["name", "when", "text"].iter().all(|f| fields.iter().any(|(k, _)| k == f)) {
                            changes.extend(fields.into_iter().map(|(f, v)| log.set(now, ROUTINE, &r.id, &f, v)));
                        } else {
                            tracing::warn!("routine {} of {} is not on the account: it does not fit", r.name, t.name);
                        }
                    }
                    continue;
                }
                let (Some(held), Some((kept, kept_keys))) = (held, kept) else { continue };
                let Some(on) = switches.get(&(t.workspace.clone(), "enabled".to_string())).map(|c| &c.stamp) else { continue };
                let reaches = !left && held.waits.is_none() && held.home.as_deref().is_none_or(|h| h == me);
                // What this host kept was changed by nobody since.
                let newer = |f: &str, s: &Stamp| kept.stamps.get(f) != Some(s) && (s.ms, s.n) >= (on.ms, on.n);
                let set_since = |f: &str| held.stamps.get(f).is_some_and(|s| newer(f, s));
                let with_theirs = |keys: &[String]| keys.iter().chain(held.access.projects.iter().filter(|k| !known.contains(*k))).cloned().collect::<Vec<_>>();
                let was = values_of(&kept.row, with_theirs(kept_keys));
                let mut values: Vec<_> = values_of(t, with_theirs(keys)).into_iter().filter(|v| !was.contains(v)).collect();
                // Of one that waits for a home, or of a value changed on the
                // log since it was kept, only what is narrower here.
                let waits = held.waits.is_some();
                let own = access_of(t, with_theirs(keys)).into_iter().map(|(f, v)| (f.to_string(), v)).collect();
                let last = now_log.records_where(TEAMMATE_ACCESS, |_| true).remove(&t.id).unwrap_or_default();
                let narrower = narrower_access(&own, &last);
                for v in values.iter_mut().filter(|v| v.0 == TEAMMATE_ACCESS && (waits || held.stamps.get(&v.2) != kept.stamps.get(&v.2))) {
                    v.3 = narrower.get(&v.2).unwrap_or(&v.3).clone();
                }
                for (kind, id, at, v) in values.into_iter().filter(|v| if v.0 == TEAMMATE_ACCESS { reaches || waits } else { !set_since(&v.2) } && !now_log.is_deleted(v.0, &v.1)) {
                    let fields = changed_team(now_log, kind, &id, fitting(kind, &t.name, [(at.rsplit('/').next().unwrap_or_default(), v)]));
                    let (ms, n) = brought_at(on, held.stamps.get(&at), &member);
                    // Nobody else has a routine made here.
                    let new = now_log.first_change(kind, &id).is_none();
                    changes.extend(fields.into_iter().map(|(f, v)| if new { log.set(now, kind, &id, &f, v) } else { log.set_at(ms, n, kind, &id, &f, v) }));
                }
                if t.paused != kept.row.paused && t.paused != held.paused {
                    let (kind, field, after) = match t.paused {
                        true => (TEAMMATE, "paused_at", permission_records(now_log, TEAMMATE_ACCESS).remove(&t.id).and_then(|r| counted(TEAMMATE_ACCESS, &r, "resumed_at")).and_then(|r| r.as_u64())),
                        false => (TEAMMATE_ACCESS, "resumed_at", latest_pauses(now_log).get(t.id.as_str()).copied()),
                    };
                    // A pause goes whatever was set since; a resume only of a
                    // pause from before the switch.
                    if t.paused || reaches && !set_since("paused_at") && after.is_none_or(|p| p <= on.ms) {
                        let at = on.ms.max(after.map_or(0, |a| a.saturating_add(1)));
                        changes.push(log.set_at(at, on.n, kind, &t.id, field, json!(at)));
                    }
                }
                let gone_here = |id: &str| kept.row.routines.iter().any(|k| k.id == id) && !t.routines.iter().any(|o| o.id == id);
                let changed_since = |id: &str| held.stamps.iter().any(|(f, s)| f.split_once('/').is_some_and(|(r, _)| r == id) && newer(f, s));
                for r in held.routines.iter().filter(|r| gone_here(&r.id) && !changed_since(&r.id)) {
                    changes.push(log.delete(now, ROUTINE, &r.id));
                }
            }
            wrote = changes.clone();
            Ok(changes)
        })?;
        Ok(wrote)
    }

    /// Writes the team changes `make` gives into this member's log and
    /// sends them on (X127); nothing when it gives none or refuses. `make`
    /// gets the log as it is, a copy to set them in, and this host's
    /// worker id.
    fn change_team(&self, make: impl FnOnce(&Log, &mut Log, &str) -> Result<Vec<Change>>) -> Result<()> {
        let changes = {
            let mut account = self.account.lock().unwrap();
            let a = account.as_mut().context("the team is kept in the account")?;
            let me = log_owner(a.log.member()).context("this host has no worker id")?.to_string();
            let mut log = a.log.clone();
            let mut changes = make(&a.log, &mut log, &me)?;
            if !self.team_sync_available() {
                bail!(TEAM_SYNC_LOCKED);
            }
            // On the central host, its own hire is confirmed with it.
            changes.extend(confirm_homes(&a.log, &mut log, self.central_here(), now_ms()));
            if changes.is_empty() {
                return Ok(());
            }
            write_private(&a.path, &log)?;
            a.log = log;
            changes
        };
        self.account_changed(changes);
        Ok(())
    }

    /// A host's Git settings as they hold on it (X55): its own, `own`, with
    /// the account's fields on top where the account has them.
    pub fn git_settings_over(&self, own: moonlet_proto::types::GitSettings) -> moonlet_proto::types::GitSettings {
        git_over(own, self.with_log(git_account_in))
    }

    /// The archive fields this member's app asked of its central host that
    /// it has not made its own yet (X55, X127), each with the value asked
    /// last: the app shows them as waiting. None on the central host, and
    /// without one; a member linked anew waits on the central host named
    /// before until its new one answers.
    pub fn git_asked(&self) -> Map<String, Value> {
        let account = self.account.lock().unwrap();
        let Some(a) = account.as_ref() else { return Map::new() };
        let Some(referee) = referee_of(&a.log).filter(|r| log_owner(a.log.member()) != Some(*r)) else { return Map::new() };
        let me = a.log.member();
        let mut latest: Map<String, ((u64, u32), Value)> = Map::new();
        for r in a.log.asks().iter().filter(|r| r.member == me) {
            let Some(c) = a.log.get(&r.member, r.seq) else { continue };
            let ChangeOp::Set { field, value } = &c.op else { continue };
            if c.kind != GIT_ARCHIVE.as_str() || c.id != GIT || taken_over(&a.log, c, referee) {
                continue;
            }
            let at = (c.stamp.ms, c.stamp.n);
            if latest.get(field).is_none_or(|(was, _)| *was < at) {
                latest.insert(field.clone(), (at, value.clone()));
            }
        }
        latest.into_iter().map(|(f, (_, v))| (f, v)).collect()
    }

    /// Brings this host's own account-wide Git settings, `own` from its
    /// `git.toml`, into the account at a start (X55), for those the
    /// account holds none of yet and that are not the defaults. A member
    /// writes the branch prefix stamped as old as can be, so the central
    /// host's and any later change win. An archive field is written only by
    /// the central host with other Macs in its account, and only with the
    /// value that removes least, so no start makes a Mac remove more than its
    /// own `git.toml` says; any other stays this host's own until the account
    /// sets the field. Gives the archive fields this host keeps so.
    pub fn seed_git_settings(&self, own: &moonlet_proto::types::GitSettings, central: bool) -> Result<Vec<String>> {
        let own = serde_json::to_value(own)?;
        let defaults = serde_json::to_value(moonlet_proto::types::GitSettings::default())?;
        let changed = |f: &str| own.get(f).filter(|v| defaults.get(f) != Some(*v) && git_field_fits(f, v)).cloned();
        let (changes, kept) = {
            let mut account = self.account.lock().unwrap();
            let a = account.as_mut().context("the account-wide Git settings are kept in the account")?;
            let holds = git_account_in(&a.log);
            let mut log = a.log.clone();
            let mut changes = Vec::new();
            let mut kept = Vec::new();
            for (kind, fields) in [(GIT_DEFAULTS, &GIT_DEFAULTS_FIELDS[..]), (GIT_ARCHIVE, &GIT_ARCHIVE_FIELDS[..])] {
                for f in fields {
                    let Some(value) = changed(f).filter(|_| !holds.contains_key(*f)) else { continue };
                    if kind == GIT_ARCHIVE && !(central && has_others(&a.log) && value == careful_archive_value(f)) {
                        kept.push(f.to_string());
                    } else if central {
                        changes.push(log.set(now_ms(), kind, GIT, f, value));
                    } else {
                        changes.push(log.set_oldest(kind, GIT, f, value));
                    }
                }
            }
            if !changes.is_empty() {
                write_private(&a.path, &log)?;
                a.log = log;
            }
            (changes, kept)
        };
        for field in &kept {
            tracing::info!(field = field.as_str(), "this Mac keeps its own Git setting until the account sets it; from then the account's counts");
        }
        if !changes.is_empty() {
            self.account_changed(changes);
        }
        Ok(kept)
    }

    /// Sets account-wide Git settings `fields` (X55) as this member's
    /// changes, made for its app, and sends them on. The branch prefix
    /// counts at once, on every member; an archive field is asked of the
    /// central host, and counts once it made the change its own. A field
    /// that is not the account's, or a value that does not fit, is
    /// refused, and nothing is set. On a member, one with the value that
    /// counts, or that its app still asks for, stays as it is. On a central
    /// host with no other Mac in its account, an archive field is left to
    /// its own `git.toml`, unless the log holds a value that counts over it.
    pub fn set_git_account(&self, fields: &serde_json::Map<String, Value>) -> Result<()> {
        for (field, value) in fields {
            if !account_git_field(field) {
                bail!("{field} is not an account-wide Git setting");
            }
            if !git_field_fits(field, value) {
                bail!("{value} cannot be the account's {field}");
            }
        }
        let changes = {
            let mut account = self.account.lock().unwrap();
            let a = account.as_mut().context("the account-wide Git settings are kept in the account")?;
            let defaults = a.log.records(GIT_DEFAULTS).remove(GIT).unwrap_or_default();
            // What counts, or what this member's app still asks: a value its
            // log holds that its app never set is no reason not to ask.
            let seen = {
                let counts = counting(&a.log, GIT_ARCHIVE);
                let asked: BTreeSet<(&str, u64)> = a.log.asks().iter().map(|r| (r.member.as_str(), r.seq)).collect();
                records_by_order(&a.log, GIT_ARCHIVE, |c| asked.contains(&(c.stamp.member.as_str(), c.seq)) || counts(c)).remove(GIT).unwrap_or_default()
            };
            let alone = self.central_here() && !has_others(&a.log);
            let mut log = a.log.clone();
            let mut plain = Vec::new();
            let mut asked = Vec::new();
            for (field, value) in fields {
                let (kind, had, into) = if GIT_ARCHIVE_FIELDS.contains(&field.as_str()) {
                    (GIT_ARCHIVE, &seen, &mut asked)
                } else {
                    (GIT_DEFAULTS, &defaults, &mut plain)
                };
                if alone && kind == GIT_ARCHIVE && !had.contains_key(field) {
                    continue;
                }
                // Set again on the central host, an archive field is written
                // again: a member may keep another from one before it (X89).
                if had.get(field) != Some(value) || (kind == GIT_ARCHIVE && self.central_here()) {
                    into.push(log.set(now_ms(), kind, GIT, field, value.clone()));
                }
            }
            // What a host sets as its own central host is no other's: it is
            // not asked of one it is linked to later.
            if !asked.is_empty() && !self.central_here() {
                ask(&mut log, &asked);
            }
            plain.extend(asked);
            if plain.is_empty() {
                return Ok(());
            }
            write_private(&a.path, &log)?;
            a.log = log;
            plain
        };
        self.account_changed(changes);
        Ok(())
    }

    /// The account's sign-ins (X75), in their order: the records, and each
    /// default that was never edited nor removed. The defaults without an
    /// account.
    pub fn sign_ins(&self) -> Vec<moonlet_proto::types::SignIn> {
        match self.account.lock().unwrap().as_ref() {
            Some(a) => sign_ins_in(&a.log),
            None => default_sign_ins(),
        }
    }

    /// Makes the account's sign-ins `entries`, in that order, as this
    /// member's changes, and sends them on: changed fields are set, and an
    /// entry no longer listed is removed for good.
    pub fn set_sign_ins(&self, entries: &[moonlet_proto::types::SignIn]) -> Result<()> {
        for e in entries {
            if e.id.is_empty() || e.name.trim().is_empty() || e.login.trim().is_empty() || e.check.trim().is_empty() {
                bail!("a sign-in needs a name, a sign-in command and a check command");
            }
        }
        let changes = {
            let mut account = self.account.lock().unwrap();
            let a = account.as_mut().context("sign-ins are kept in the account")?;
            // What is removed comes from the same log the changes go to, so
            // an entry another save added meanwhile is not missed.
            let now_list = sign_ins_in(&a.log);
            let records = a.log.records(SIGN_IN);
            let mut log = a.log.clone();
            let mut changes = Vec::new();
            for (n, e) in entries.iter().enumerate() {
                let had = records.get(&e.id).cloned().unwrap_or_default();
                let fields = [
                    ("name", json!(e.name.trim())),
                    ("login", json!(e.login.trim())),
                    ("check", json!(e.check.trim())),
                    ("order", json!(format!("{n:04}"))),
                ];
                for (field, value) in fields {
                    if had.get(field) != Some(&value) {
                        changes.push(log.set(now_ms(), SIGN_IN, &e.id, field, value));
                    }
                }
            }
            for gone in now_list.iter().filter(|g| !entries.iter().any(|e| e.id == g.id)) {
                changes.push(log.delete(now_ms(), SIGN_IN, &gone.id));
            }
            if changes.is_empty() {
                return Ok(());
            }
            write_private(&a.path, &log)?;
            a.log = log;
            changes
        };
        self.account_changed(changes);
        Ok(())
    }

    /// The sessions of the account (X72), by session id; none without an
    /// account. Only the changes of the member that made a session count,
    /// and its `owner` must be that member: a member cannot claim another's
    /// session, nor make one in another's name.
    ///
    /// Who owns a session, its ownership number and its pin (X73) are the
    /// central host's to change: changes to those fields count from the
    /// central host, the referee, and from the session's maker only until
    /// the referee names an owner. The other fields count from the referee
    /// and from the member that owns the session now. No stamp a member
    /// gives its changes decides who made or owns a session.
    pub fn session_records(&self) -> Map<String, Record> {
        self.with_account(|a| a.sessions().0.clone())
    }

    /// Session `id`'s record, as [`Self::session_records`] gives it.
    pub fn session_record(&self, id: &str) -> Option<Record> {
        self.with_account(|a| a.sessions().0.get(id).cloned())
    }

    /// The sessions the account says have ended: those whose record, as
    /// [`Self::session_records`] counts it, is archived, and those deleted
    /// by a member whose delete counts. A session the log has no record of
    /// is not among them: the log may be one made again, or not have heard
    /// from the session's member yet (X72).
    pub fn ended_sessions(&self) -> BTreeSet<String> {
        self.with_account(|a| {
            let view = a.sessions();
            let (records, deleted) = &*view;
            records
                .iter()
                .filter(|(_, r)| r.get("archived").and_then(Value::as_bool).unwrap_or(false))
                .map(|(id, _)| id.clone())
                .chain(deleted.iter().cloned())
                .collect()
        })
    }

    /// Makes `owner` the owner of session `id` with ownership number
    /// `epoch`, as this member's changes: the central host, the referee
    /// (X73). False without an account.
    pub fn set_session_owner(&self, id: &str, owner: &str, epoch: u64, pinned: Option<&str>) -> bool {
        let changes = {
            let mut account = self.account.lock().unwrap();
            let Some(a) = account.as_mut() else { return false };
            let mut log = a.log.clone();
            let now = now_ms();
            // The record as it is here goes with the move: from then on
            // only the new owner's changes count, so the former owner's
            // fields are kept as this member's.
            let record = a.sessions().0.get(id).cloned().unwrap_or_default();
            let mut changes: Vec<Change> = record
                .into_iter()
                .filter(|(field, _)| !OWNERSHIP.contains(&field.as_str()))
                .map(|(field, value)| log.set(now, SESSION, id, &field, value))
                .collect();
            changes.extend([
                log.set(now, SESSION, id, "owner", json!(owner)),
                log.set(now, SESSION, id, "epoch", json!(epoch)),
                log.set(now, SESSION, id, "pinned", json!(pinned)),
            ]);
            if let Err(e) = write_private(&a.path, &log) {
                tracing::warn!("cannot save a session's owner: {e:#}");
                return false;
            }
            a.log = log;
            changes
        };
        self.emit_sessions();
        self.account_changed(changes);
        true
    }

    /// Makes this host, its account's central host, the referee of the
    /// records that act as permissions (X89, X74): once, and again after
    /// another central host's word counted here (`previous`). It first makes its
    /// own every value of them that counts here now, each with the time and
    /// counter of the change that gave it, so nothing anyone set changes,
    /// then writes its [`REFEREE`] record. From then on, on every member, a
    /// host's worker settings count only from that host and the central
    /// host, and a project's approval and copied files only from the
    /// central host and the member reading them. No teammate's home or access
    /// carries over (X127), but under a former worker id of this host's.
    /// `previous` is the central host whose word counted here until now, or
    /// else the one whose place this host took since its last record, cut
    /// short by a stop; without one, or when it never refereed them, every
    /// member's did.
    pub fn referee_permissions(&self, previous: Option<&str>) {
        if self.central_here() {
            self.set_central_account(None);
        }
        let changes = {
            let mut account = self.account.lock().unwrap();
            let Some(a) = account.as_mut() else { return };
            let Some(me) = log_owner(a.log.member()).map(String::from) else { return };
            // Once is enough while no other central host's word counted
            // here since: a host that refereed itself before it joined
            // another's account takes over again when made central host.
            // Under a former worker id of this host's (link.json made
            // again), what counted then is what counts now.
            let former = a
                .log
                .former()
                .iter()
                .filter_map(|n| log_owner(n))
                .find(|w| *w != me && refereed_by(&a.log, w))
                .map(String::from);
            let own = a.log.changes_of(REFEREE).filter(|c| c.stamp.member == a.log.member()).filter(|c| c.id == me || set_to(c) == Some((REPLACED_BY, &json!(me))));
            let cut_short = own.max_by_key(|c| c.seq).map(|c| c.id.as_str()).filter(|id| *id != me);
            let previous = previous.or(cut_short).map(String::from);
            let renamed = former.filter(|_| previous.is_none() && !refereed_by(&a.log, &me));
            let previous = previous.or(renamed.clone());
            let again = previous.as_deref().is_some_and(|p| p != me);
            if !self.central_here() || (refereed_by(&a.log, &me) && !again) {
                return;
            }
            let before = previous.as_deref().filter(|p| refereed_by(&a.log, p));
            let mut log = a.log.clone();
            let mut changes = Vec::new();
            for kind in PERMISSIONS.into_iter().filter(|k| ![TEAMMATE_HOME, TEAMMATE_ACCESS].contains(k)) {
                // Setup approvals never counted from every member: only
                // those the central host before made its own carry over.
                let counted = |c: &Change| {
                    kept_from_before(&a.log, c)
                        || match before {
                            None => !central_only(kind.as_str()),
                            Some(p) => permission_counts(c, Some(&me), p, &Homes::new()),
                        }
                };
                let (old, old_deleted) = latest_where(&a.log, kind, counted);
                let (new, new_deleted) = latest_where(&a.log, kind, |c| permission_counts(c, Some(&me), &me, &Homes::new()));
                for ((id, field), c) in &old {
                    let ChangeOp::Set { value, .. } = &c.op else { continue };
                    let own = new.get(&(id.clone(), field.clone()));
                    let same = own.is_some_and(|n| matches!(&n.op, ChangeOp::Set { value: v, .. } if v == value));
                    if !same {
                        // This host's own word from before, which did not
                        // count since, stays behind the one that did.
                        let (ms, n) = own.filter(|n| n.stamp > c.stamp).map_or((c.stamp.ms, c.stamp.n), |n| (n.stamp.ms, n.stamp.n.saturating_add(1)));
                        changes.push(log.set_at(ms, n, kind, id, field, value.clone()));
                    }
                }
                for id in old_deleted.difference(&new_deleted) {
                    if let Some(c) = a.log.changes_of(kind).filter(|c| c.id == *id && c.op == ChangeOp::Delete).min_by(|x, y| x.stamp.cmp(&y.stamp)) {
                        changes.push(log.delete_at(c.stamp.ms, c.stamp.n, kind, id));
                    }
                }
            }
            let now = now_ms();
            // Under a new worker id its term goes on, with that one's time.
            let went_on = renamed.as_deref().and_then(|p| took_over(&a.log, Some(p))).filter(|t| since(t).is_some());
            changes.push(if let Some(t) = went_on { log.set_at(t.stamp.ms, t.stamp.n, REFEREE, &me, "since", json!(now)) } else { log.set(now, REFEREE, &me, "since", json!(now)) });
            if let Some(p) = &renamed {
                for ((id, field), c) in latest_where(&a.log, TEAMMATE_ACCESS, |c| log_owner(&c.stamp.member) == Some(p)).0 {
                    changes.extend(set_to(c).map(|(_, v)| log.set_at(c.stamp.ms, c.stamp.n, TEAMMATE_ACCESS, &id, &field, v.clone())));
                }
                for (id, (host, epoch)) in teammate_homes(&a.log, Some(p)) {
                    changes.extend(home_changes(&mut log, now, &id, if host == *p { &me } else { &host }, epoch, None));
                }
            }
            changes.extend(confirm_homes(&a.log, &mut log, self.central_here(), now));
            if let Err(e) = write_private(&a.path, &log) {
                tracing::warn!("cannot referee the account's permissions: {e:#}");
                return;
            }
            a.log = log;
            changes
        };
        // The members get the record and the copies; here no home from before
        // counts any more (X127).
        self.account_changed(changes);
        self.sync_team();
    }

    /// Whether this member's central host referees the records that act as
    /// permissions ([`Self::referee_permissions`]).
    pub fn permissions_refereed(&self) -> bool {
        self.with_log(|log| permission_gate(log).is_some())
    }

    /// This member's own changes, made for its app, that its central host
    /// has not made its own yet: asked again with each `account.sync`
    /// (X89, X74). One it made its own, or that a later change of its
    /// passed, is asked no more. None without a central host.
    pub fn permission_asks(&self) -> Vec<ChangeRef> {
        let mut account = self.account.lock().unwrap();
        let Some(a) = account.as_mut() else { return Vec::new() };
        let Some(referee) = a.log.account().map(String::from) else { return Vec::new() };
        let me = a.log.member().to_string();
        let pending: Vec<ChangeRef> = a
            .log
            .asks()
            .iter()
            .filter(|r| r.member == me && a.log.get(&r.member, r.seq).is_some_and(|c| !taken_over(&a.log, c, &referee)))
            .cloned()
            .collect();
        if pending.len() != a.log.asks().len() {
            let mut log = a.log.clone();
            log.set_asks(pending.clone());
            match write_private(&a.path, &log) {
                Ok(()) => a.log = log,
                Err(e) => tracing::warn!("cannot save what this member asks its central host: {e:#}"),
            }
        }
        pending
    }

    /// On the central host: makes its own the changes member `worker`
    /// asks it to (`account.sync`'s `asks`), each with the time and counter
    /// of the member's change, so the latest change still wins (X89, X74).
    /// Only that member's own changes it already holds, to a project's
    /// approval or copied files, holding what those allow, and not passed
    /// by a later change of its own. Gives how many it made its own.
    pub fn take_over(&self, worker: &str, asks: &[ChangeRef]) -> usize {
        let changes = {
            let mut account = self.account.lock().unwrap();
            let Some(a) = account.as_mut() else { return 0 };
            let Some(me) = log_owner(a.log.member()).map(String::from) else { return 0 };
            if !self.central_here() {
                return 0;
            }
            let mut log = a.log.clone();
            let mut changes = Vec::new();
            for r in asks {
                let Some(c) = a.log.get(&r.member, r.seq) else { continue };
                let Some(kind) = ASKED.into_iter().find(|k| k.as_str() == c.kind) else { continue };
                if log_owner(&r.member) != Some(worker) || !permission_fits(c) || taken_over(&log, c, &me) {
                    continue;
                }
                let ChangeOp::Set { field, value } = &c.op else { continue };
                changes.push(log.set_at(c.stamp.ms, c.stamp.n, kind, &c.id, field, value.clone()));
            }
            if changes.is_empty() {
                return 0;
            }
            if let Err(e) = write_private(&a.path, &log) {
                tracing::warn!("cannot take over a member's account changes: {e:#}");
                return 0;
            }
            a.log = log;
            changes
        };
        let applied = self.account.lock().unwrap().as_ref().map(|a| a.applied.clone()).unwrap_or_default();
        for f in applied {
            f(&changes);
        }
        let n = changes.len();
        self.account_changed(changes);
        n
    }

    /// Each member's name as it calls itself, by worker id (X71).
    pub fn member_names(&self) -> Map<String, String> {
        self.with_log(names_in)
    }

    /// Called with the changes this member takes from the others, after
    /// the listeners added before.
    pub fn on_account_applied(&self, f: impl Fn(&[Change]) + Send + Sync + 'static) {
        if let Some(a) = self.account.lock().unwrap().as_mut() {
            a.applied.push(Arc::new(f));
        }
    }

    /// This member's sessions as its apps and phones see them (X73):
    /// without those the account gives another member, which this member
    /// is about to let go of. Until then they would show twice: here, and
    /// where they run now. One it runs anyway ([`Self::keep_listed`]) stays.
    pub fn listed_sessions(&self) -> Vec<Session> {
        let here = self.kept_listed.lock().unwrap().clone();
        let given = self.with_account(|a| {
            let Some(me) = log_owner(a.log.member()) else {
                return BTreeSet::new();
            };
            a.sessions()
                .0
                .iter()
                .filter(|(_, r)| r.get("owner").and_then(Value::as_str).is_some_and(|o| o != me))
                .map(|(id, _)| id.clone())
                .collect::<BTreeSet<String>>()
        });
        self.list_sessions()
            .into_iter()
            .filter(|s| !given.contains(&s.id) || here.contains(&s.id))
            .collect()
    }

    /// The sessions this member made (X73), whoever runs them now: those
    /// it named itself the owner of, as their maker does. The central host,
    /// the referee, has none by this measure.
    pub fn sessions_made_here(&self) -> BTreeSet<String> {
        self.with_log(|log| {
            let Some(me) = log_owner(log.member()) else {
                return BTreeSet::new();
            };
            session_claims(log, referee_of(log))
                .into_iter()
                .filter(|(_, claims)| claims.contains(me))
                .map(|(id, _)| id.to_string())
                .collect()
        })
    }

    /// When the central host, the referee, last named session `id`'s owner
    /// (ms): when it last moved (X73). None for a session it never named.
    pub fn session_moved_at(&self, id: &str) -> Option<u64> {
        self.with_log(|log| {
            log_owner(log.member())?;
            let referee = referee_of(log)?;
            log.changes_of(SESSION)
                .filter(|c| c.id == id && log_owner(&c.stamp.member) == Some(referee))
                .filter(|c| matches!(&c.op, moonlet_proto::types::ChangeOp::Set { field, .. } if field == "owner"))
                .map(|c| c.stamp.ms)
                .max()
        })
    }

    /// The sessions [`Self::keep_listed`] keeps listed now.
    pub fn kept_listed(&self) -> BTreeSet<String> {
        self.kept_listed.lock().unwrap().clone()
    }

    /// Keeps listing session `id` as this member's own whatever the
    /// account's record says (X73), while `yes`: a takeover the central
    /// host has not answered yet, or a session brought here before the
    /// news of it arrived.
    pub fn keep_listed(&self, id: &str, yes: bool) {
        let changed = {
            let mut here = self.kept_listed.lock().unwrap();
            if yes { here.insert(id.to_string()) } else { here.remove(id) }
        };
        if changed {
            self.emit_sessions();
        }
    }

    /// Whether this member shares an account (X68).
    pub fn has_account(&self) -> bool {
        self.account.lock().unwrap().is_some()
    }

    /// Called with every change this member makes, to send it on.
    pub fn on_account_change(&self, f: impl Fn(Vec<Change>) + Send + Sync + 'static) {
        if let Some(a) = self.account.lock().unwrap().as_mut() {
            a.listener = Some(Arc::new(f));
        }
    }

    /// Hands `changes`, just made here, to the listener, after this
    /// member's own changes that making them stamped again
    /// ([`Log::take_restamped`]): those go out as promptly, whenever in an
    /// exchange they were stamped (X68). A change in `changes` stamped
    /// again since goes only as stamped again.
    pub(super) fn account_changed(&self, changes: Vec<Change>) {
        let (f, again) = {
            let mut account = self.account.lock().unwrap();
            let Some(a) = account.as_mut() else { return };
            let Some(f) = a.listener.clone() else { return };
            (f, a.log.take_restamped())
        };
        // One made earlier in the same batch, then stamped again, goes
        // once, as stamped again.
        let numbers: std::collections::HashSet<(&str, u64)> = again.iter().map(|c| (c.stamp.member.as_str(), c.seq)).collect();
        let changes: Vec<Change> = changes.into_iter().filter(|c| !numbers.contains(&(c.stamp.member.as_str(), c.seq))).collect();
        f(again.into_iter().chain(changes).collect());
    }

    fn with_log<T: Default>(&self, f: impl FnOnce(&Log) -> T) -> T {
        self.with_account(|a| f(&a.log))
    }

    fn with_account<T: Default>(&self, f: impl FnOnce(&Account) -> T) -> T {
        self.account.lock().unwrap().as_ref().map(f).unwrap_or_default()
    }

    /// What this member has seen of the account; empty without one.
    pub fn account_version(&self) -> Version {
        self.with_log(Log::version)
    }

    /// The changes a member at `version` lacks.
    pub fn account_changes_for(&self, version: &Version) -> Vec<Change> {
        self.with_log(|log| log.missing_for(version))
    }

    /// The first of the changes a member at `version` lacks, as many as
    /// fit `budget` bytes, and whether more are missing
    /// ([`Log::missing_page`]).
    pub fn account_page(&self, version: &Version, budget: usize) -> (Vec<Change>, bool) {
        self.with_log(|log| log.missing_page(version, budget))
    }

    /// This member's log: its name, and how many of its own changes it
    /// holds counted from the first. None without an account.
    pub fn own_log(&self) -> Option<(String, u64)> {
        let account = self.account.lock().unwrap();
        let log = &account.as_ref()?.log;
        let count = log.version().get(log.member()).copied().unwrap_or(0);
        Some((log.member().to_string(), count))
    }

    /// Whether any of this member's own changes in `theirs`, what another
    /// member holds of them, differs from the one this member holds under
    /// that number: its log went back in time ([`Self::take_back_own`]).
    pub fn own_log_differs(&self, theirs: &[Change]) -> bool {
        self.with_log(|log| log.differs_from(theirs))
    }

    /// After this member's log went back in time (restored from a backup,
    /// or a write lost), takes back from `theirs`, what its central host
    /// holds of this log, the changes it lost, and sends again under new
    /// numbers the changes it made since under their numbers, which no
    /// other member took ([`crate::account::Log::take_back`]). Gives how
    /// many it sent again; an error when the log or the state could not be
    /// saved, leaving both as they were.
    pub fn take_back_own(&self, theirs: Vec<Change>) -> Result<usize> {
        let (taken, again) = {
            let mut st = self.state.lock().unwrap();
            let mut account = self.account.lock().unwrap();
            let Some(a) = account.as_mut() else { return Ok(0) };
            let mut log = a.log.clone();
            let me = log.member().to_string();
            let taken: Vec<Change> = theirs
                .iter()
                .filter(|c| c.stamp.member == me && a.log.get(&me, c.seq) != Some(*c))
                .cloned()
                .collect();
            if taken.is_empty() {
                return Ok(0);
            }
            let again = log.take_back(theirs);
            let mut next = st.clone();
            lay_onto(&mut next, &log);
            write_private(&a.path, &log).and_then(|()| self.save(&next))?;
            a.log = log;
            *st = next;
            (taken, again)
        };
        tracing::warn!(
            "this member's account log went back in time (restored from a backup, or a write lost): took back {} of its changes from the central host, and sends {} made since again under new numbers",
            taken.len(),
            again.len()
        );
        let sent = again.len();
        if !again.is_empty() {
            self.account_changed(again);
        }
        self.emit_all();
        let applied = self.account.lock().unwrap().as_ref().map(|a| a.applied.clone()).unwrap_or_default();
        for f in applied {
            f(&taken);
        }
        Ok(sent)
    }

    /// Notes that this member's central host counts `n` of its own
    /// changes, from their last exchange: those are never stamped again
    /// ([`Log::set_shared`]).
    pub fn set_own_counted(&self, n: u64) {
        if let Some(a) = self.account.lock().unwrap().as_mut() {
            a.log.set_shared(n);
        }
    }

    /// Whether this member holds any of its own changes after the first
    /// `counted` stamped past [`Log::limit`]: made while its clock was
    /// wrong, so its central host may have refused them.
    pub fn own_changes_ahead(&self, counted: u64) -> bool {
        self.with_log(|log| log.own_ahead_after(now_ms(), counted))
    }

    /// Stamps again, now, this member's own changes the others refused for
    /// a stamp from a clock that was wrong, and sends them
    /// ([`Log::restamp_ahead`]): its central host counts `counted` of this
    /// member's changes and holds `theirs` after them. A central host,
    /// which no other member referees, passes 0 and none. Gives how many it
    /// sent; an error when the log or the state could not be saved,
    /// leaving both as they were.
    pub fn restamp_own(&self, counted: u64, theirs: &[Change]) -> Result<usize> {
        let again = {
            let mut st = self.state.lock().unwrap();
            let mut account = self.account.lock().unwrap();
            let Some(a) = account.as_mut() else { return Ok(0) };
            // Every member's exchange asks on a central host: the log is
            // copied only when there is something to stamp again.
            if !a.log.own_ahead_after(now_ms(), counted) {
                return Ok(0);
            }
            let mut log = a.log.clone();
            let again = log.restamp_ahead(now_ms(), counted, theirs);
            if again.is_empty() {
                return Ok(0);
            }
            let mut next = st.clone();
            lay_onto(&mut next, &log);
            write_private(&a.path, &log).and_then(|()| self.save(&next))?;
            a.log = log;
            *st = next;
            again
        };
        tracing::warn!(
            "{} of this member's account changes were stamped while its clock was wrong, and its central host refused them: stamped them again by its clock",
            again.len()
        );
        let sent = again.len();
        self.account_changed(again);
        self.emit_all();
        Ok(sent)
    }

    /// Takes in changes from other members, and shows what they change.
    /// Returns those it had not seen and kept: the ones to pass on.
    pub fn apply_account(&self, changes: Vec<Change>) -> Vec<Change> {
        let Some(limit) = self.account.lock().unwrap().as_ref().map(|a| a.log.limit(now_ms())) else {
            return Vec::new();
        };
        let (changes, ahead): (Vec<Change>, Vec<Change>) =
            changes.into_iter().partition(|c| c.stamp.ms <= limit);
        if let Some(c) = ahead.first() {
            tracing::warn!(member = %c.stamp.member, "refused {} account changes stamped more than a day ahead", ahead.len());
        }
        let (taken, own) = {
            let mut st = self.state.lock().unwrap();
            let mut account = self.account.lock().unwrap();
            let Some(a) = account.as_mut() else {
                return Vec::new();
            };
            let mut log = a.log.clone();
            // A change under a number already held with other content: its
            // member's log went back in time and numbers new changes as it
            // did lost ones. Only the first counts, so this one is dropped;
            // that member takes its lost changes back and sends this one
            // again under a new number once it links.
            let reused: Vec<&Change> = changes
                .iter()
                .filter(|c| log.get(&c.stamp.member, c.seq).is_some_and(|held| held != *c))
                .collect();
            if let Some(c) = reused.first() {
                tracing::warn!(
                    member = %c.stamp.member,
                    "dropped {} account changes under numbers already used for others: that member's log went back in time",
                    reused.len()
                );
            }
            // Only the first of two changes under one number counts, as in
            // the log, so the others are never handed the second.
            let mut seen = std::collections::HashSet::new();
            let new: Vec<Change> = changes
                .into_iter()
                .filter(|c| !log.has(&c.stamp.member, c.seq) && seen.insert((c.stamp.member.clone(), c.seq)))
                .collect();
            if new.is_empty() {
                return Vec::new();
            }
            log.apply(new.clone());
            let mut next = st.clone();
            lay_onto(&mut next, &log);
            // Another member's merge can move this member's sessions to
            // another workspace: their records follow (X72).
            let mut own = session_changes(&next, &mut log, now_ms(), &[]);
            own.extend(name_makers(&a.log, &mut log, now_ms()));
            own.extend(confirm_homes(&a.log, &mut log, self.central_here(), now_ms()));
            match write_private(&a.path, &log).and_then(|()| self.save(&next)) {
                Ok(()) => {
                    a.log = log;
                    *st = next;
                    (new, Some(own))
                }
                Err(e) => {
                    tracing::warn!("cannot save the account's changes: {e:#}");
                    (Vec::new(), None)
                }
            }
        };
        let changed = own.is_some();
        if let Some(own) = own.filter(|o| !o.is_empty()) {
            self.account_changed(own);
        }
        if changed {
            self.emit_all();
            let applied = self.account.lock().unwrap().as_ref().map(|a| a.applied.clone()).unwrap_or_default();
            for f in applied {
                f(&taken);
            }
            if taken.iter().any(|c| super::team_sync::TEAM_KINDS.contains(&c.kind.as_str())) {
                self.sync_team();
            }
        }
        taken
    }
}

/// The [`FOLDER_PURGE`] records that count in `log`, each as a [`Purge`];
/// one with no hash for its id or no stamp is none.
fn folder_purges_in(log: &Log) -> Vec<Purge> {
    permission_records(log, FOLDER_PURGE)
        .into_iter()
        .filter_map(|(id, r)| {
            let through = serde_json::from_value::<Stamp>(r.get("through")?.clone()).ok()?;
            Some(Purge { hash: crate::hash::sha256_from_hex(&id)?, through })
        })
        .collect()
}

fn team_sync_enabled_in(log: &Log, workspace: &str) -> bool {
    permission_records(log, TEAM_SYNC).get(workspace).and_then(|r| r.get("enabled")) == Some(&Value::Bool(true))
}

fn team_files_enabled_in(log: &Log, workspace: &str) -> bool {
    permission_records(log, TEAM_FILES).get(workspace).and_then(|r| r.get("enabled")) == Some(&Value::Bool(true))
}

/// Whether `command` is approved, in `log`, as the setup of the project
/// whose identity key is `key` ([`permission_records`]).
fn setup_approved_in(log: &Log, key: &str, command: &str) -> bool {
    permission_records(log, SETUP_APPROVAL).get(key).and_then(|r| r.get(command)) == Some(&Value::Bool(true))
}

/// The setup records in `log` ([`SessionManager::setup_records`]).
fn setup_records_in(log: &Log) -> Map<String, Record> {
    log.records_where(SETUP, |c| match &c.op {
        ChangeOp::Set { field, .. } if SETUP_REPORT.contains(&field.as_str()) => {
            log_owner(&c.stamp.member) == Some(crate::account::setup_record_worker(&c.id))
        }
        ChangeOp::Set { .. } => true,
        ChangeOp::Delete => false,
    })
}

/// Whether the central host `referee` made, in `log`, a change to the
/// field of `c` (or deleted its record) at `c`'s time or later: `c` was
/// made its own, or can no longer win.
fn taken_over(log: &Log, c: &Change, referee: &str) -> bool {
    let field = |op: &ChangeOp| match op {
        ChangeOp::Set { field, .. } => Some(field.clone()),
        ChangeOp::Delete => None,
    };
    log.changes_of_kind(&c.kind).any(|d| {
        d.id == c.id
            && log_owner(&d.stamp.member) == Some(referee)
            && (d.op == ChangeOp::Delete || field(&d.op) == field(&c.op))
            && (d.stamp.ms, d.stamp.n) >= (c.stamp.ms, c.stamp.n)
    })
}

/// Adds `changes`, this member's own made for its app, to what it asks its
/// central host to make its own (X89, X74), in place of any earlier ask
/// for the same field: only the latest of them could still win.
fn ask(log: &mut Log, changes: &[Change]) {
    let field = |c: &Change| match &c.op {
        ChangeOp::Set { field, .. } => Some((c.kind.clone(), c.id.clone(), field.clone())),
        ChangeOp::Delete => None,
    };
    let new: BTreeSet<_> = changes.iter().filter_map(field).collect();
    let mut asks: Vec<ChangeRef> = log
        .asks()
        .iter()
        .filter(|r| log.get(&r.member, r.seq).and_then(field).is_some_and(|f| !new.contains(&f)))
        .cloned()
        .collect();
    asks.extend(changes.iter().map(|c| ChangeRef { member: c.stamp.member.clone(), seq: c.seq }));
    log.set_asks(asks);
}

/// A workspace as account fields. Its profile goes by name, as each member
/// has its own folder for it.
fn workspace_fields(st: &State, w: &Workspace) -> Record {
    let profile = w
        .claude_profile
        .as_deref()
        .and_then(|id| st.profiles.iter().find(|p| p.id == id))
        .map(|p| json!(p.name))
        .unwrap_or(Value::Null);
    Record::from([
        ("name".into(), json!(w.name)),
        ("color".into(), json!(w.color)),
        ("claude_profile".into(), profile),
        ("created_at".into(), json!(w.created_at)),
    ])
}

/// A section as account fields, but for its projects (see `diff_projects`).
fn section_fields(st: &State, s: &Section) -> Record {
    let workspace = st
        .workspace_of_section(&s.id)
        .map(|i| json!(st.workspaces[i].id))
        .unwrap_or(Value::Null);
    Record::from([
        ("workspace".into(), workspace),
        ("name".into(), json!(s.name)),
        ("view".into(), json!(s.view)),
        ("created_at".into(), json!(s.created_at)),
    ])
}

/// The key of a project identity in a section's fields; `None` for a
/// project without a root, which is this member's alone.
fn identity_key(i: &ProjectIdentity) -> Option<String> {
    crate::account::identity_key(i)
}

/// A section's projects by identity, in its order: this member's own that
/// have one, then those it does not have; each says whether it is this
/// member's own.
fn section_identities(st: &State, s: &Section) -> Vec<(String, ProjectIdentity, bool)> {
    let own = s
        .project_ids
        .iter()
        .filter_map(|id| st.projects.iter().find(|p| &p.id == id))
        .map(|p| (p.identity.clone(), true));
    own.chain(s.missing.iter().map(|i| (i.clone(), false)))
        .filter_map(|(i, mine)| Some((identity_key(&i)?, i, mine)))
        .collect()
}

/// Records in `log` the changes that turn `old` into `new`.
fn diff(old: &State, new: &State, log: &mut Log, now: u64) -> Vec<Change> {
    let mut out = Vec::new();
    for w in &new.workspaces {
        let before = old
            .workspaces
            .iter()
            .find(|o| o.id == w.id)
            .map(|o| workspace_fields(old, o));
        set_changed(
            log,
            now,
            WORKSPACE,
            &w.id,
            before,
            workspace_fields(new, w),
            &mut out,
        );
    }
    for w in old
        .workspaces
        .iter()
        .filter(|o| !new.workspaces.iter().any(|w| w.id == o.id))
    {
        out.push(log.delete(now, WORKSPACE, &w.id));
    }
    for s in &new.sections {
        let before = old.sections.iter().find(|o| o.id == s.id);
        set_changed(
            log,
            now,
            SECTION,
            &s.id,
            before.map(|o| section_fields(old, o)),
            section_fields(new, s),
            &mut out,
        );
        let had = before
            .map(|o| section_identities(old, o))
            .unwrap_or_default();
        diff_projects(log, now, &s.id, &had, &section_identities(new, s), &mut out);
    }
    for s in old
        .sections
        .iter()
        .filter(|o| !new.sections.iter().any(|s| s.id == o.id))
    {
        out.push(log.delete(now, SECTION, &s.id));
    }
    for w in &new.workspaces {
        order_sections(log, now, w, &mut out);
    }
    for (from, into) in &new.merges {
        if old.merges.get(from) != Some(into) {
            out.push(log.set(now, MERGE, from, "into", json!(into)));
        }
    }
    // Only a session this change removes ends its record: one that is not
    // here yet, being taken from another member, keeps it (X73).
    let removed: Vec<String> = old
        .sessions
        .iter()
        .filter(|o| o.owner.is_none() && !new.sessions.iter().any(|s| s.id == o.id))
        .map(|o| o.id.clone())
        .collect();
    out.extend(session_changes(new, log, now, &removed));
    out
}

/// The account's sessions in `log`, as [`SessionManager::session_records`]
/// gives them (X72, X73), and the ids of
/// those deleted by a member whose delete counts: the referee, or the
/// member that owns the session now. Another member's delete is left out.
fn session_view(log: &Log) -> (Map<String, Record>, BTreeSet<String>) {
    use moonlet_proto::types::{ChangeOp, Stamp};
    let referee = referee_of(log);
    fn author(c: &Change) -> Option<&str> {
        log_owner(&c.stamp.member)
    }
    let is_referee = |c: &Change| referee.is_some() && author(c) == referee;
    let is_ownership = |c: &Change| matches!(&c.op, ChangeOp::Set { field, .. } if OWNERSHIP.contains(&field.as_str()));
    // A member chooses its own stamps, so they never decide who made a
    // session: the first owner the referee names does, the referee being
    // the one that takes each member's changes as they come
    // ([`name_makers`]). Until it names one, the maker is the one member
    // that says, in a change of its own, that it owns the session.
    let mut named: Map<&str, (&Stamp, &str)> = Map::new();
    for c in log.changes_of(SESSION).filter(|c| is_referee(c)) {
        let ChangeOp::Set { field, value } = &c.op else { continue };
        let Some(owner) = value.as_str().filter(|_| field == "owner") else { continue };
        let first = named.entry(c.id.as_str()).or_insert((&c.stamp, owner));
        if c.stamp < *first.0 {
            *first = (&c.stamp, owner);
        }
    }
    let claims = session_claims(log, referee);
    let maker = |id: &str| {
        named.get(id).map(|(_, owner)| *owner).or_else(|| {
            let claimed = claims.get(id)?;
            claimed.first().copied().filter(|_| claimed.len() == 1)
        })
    };
    // Who owns a session is its maker's word until the referee names an
    // owner, and the referee's alone from then on.
    let ownership_counts = |c: &Change| {
        is_referee(c) || (author(c).is_some() && author(c) == maker(&c.id) && !named.contains_key(c.id.as_str()))
    };
    // Each session's owners in order: when, who, and whether the referee
    // said so.
    let mut owners: Map<&str, Vec<(&Stamp, &str, bool)>> = Map::new();
    for c in log.changes_of(SESSION).filter(|c| ownership_counts(c)) {
        if let ChangeOp::Set { field, value } = &c.op
            && field == "owner"
            && let Some(owner) = value.as_str()
        {
            owners.entry(c.id.as_str()).or_default().push((&c.stamp, owner, is_referee(c)));
        }
    }
    for list in owners.values_mut() {
        list.sort_by(|a, b| a.0.cmp(b.0));
    }
    // The member that owns session `id` now: its maker until one is named.
    // Only its changes and the referee's count, whenever they say they were
    // made: a move carries the record as the referee had it, so what a
    // former owner wrote before it is kept.
    let owner_now = |id: &str| owners.get(id).and_then(|list| list.last()).map(|(_, owner, _)| *owner).or_else(|| maker(id));
    let counts = |c: &Change| {
        if is_ownership(c) {
            ownership_counts(c)
        } else {
            is_referee(c) || (author(c).is_some() && author(c) == owner_now(&c.id))
        }
    };
    let deleted = log.changes_of(SESSION).filter(|c| c.op == ChangeOp::Delete && counts(c)).map(|c| c.id.clone()).collect();
    let records = log
        .records_where(SESSION, counts)
        .into_iter()
        .filter(|(id, r)| {
            // The maker owns what it makes; only the referee moves it to
            // another member.
            let owner = r.get("owner").and_then(Value::as_str);
            owners
                .get(id.as_str())
                .and_then(|list| list.last())
                .is_some_and(|(_, last, by_referee)| owner == Some(*last) && (*by_referee || owner == maker(id)))
        })
        .collect();
    (records, deleted)
}

/// The members that say, in a change of their own, that they own each
/// session: its maker, and anyone claiming it falsely. The referee's word
/// is not a claim.
fn session_claims<'a>(log: &'a Log, referee: Option<&str>) -> Map<&'a str, BTreeSet<&'a str>> {
    let mut claims: Map<&str, BTreeSet<&str>> = Map::new();
    for c in log.changes_of(SESSION) {
        let author = log_owner(&c.stamp.member);
        if let moonlet_proto::types::ChangeOp::Set { field, value } = &c.op
            && field == "owner"
            && let Some(owner) = value.as_str()
            && author == Some(owner)
            && author != referee
        {
            claims.entry(c.id.as_str()).or_default().insert(owner);
        }
    }
    claims
}

/// On the referee, names the maker of each session in `log` it has named
/// no owner of yet (X73), `before` being its log before the changes just
/// taken: the one member that claims the session, or, when several do,
/// the one whose claim it had first. The referee takes each member's
/// changes as they come, and another member learns of a session only from
/// it, so that is the member that made it, whatever stamps the others give
/// theirs. From then on its word counts, and no claim does.
fn name_makers(before: &Log, log: &mut Log, now: u64) -> Vec<Change> {
    let Some(me) = log_owner(log.member()).filter(|me| referee_of(log) == Some(*me)).map(str::to_string) else {
        return Vec::new();
    };
    let named: BTreeSet<String> = log
        .changes_of(SESSION)
        .filter(|c| log_owner(&c.stamp.member) == Some(me.as_str()))
        .filter(|c| matches!(&c.op, moonlet_proto::types::ChangeOp::Set { field, .. } if field == "owner"))
        .map(|c| c.id.clone())
        .collect();
    let had = session_claims(before, Some(&me));
    let sole = |claims: Option<&BTreeSet<&str>>| claims.filter(|c| c.len() == 1).and_then(|c| c.first()).map(|m| m.to_string());
    let makers: Vec<(String, String)> = session_claims(log, Some(&me))
        .into_iter()
        .filter(|(id, _)| !named.contains(*id))
        .filter_map(|(id, claims)| Some((id.to_string(), sole(Some(&claims)).or_else(|| sole(had.get(id)))?)))
        .collect();
    let mut out = Vec::new();
    for (id, maker) in makers {
        let by_maker = |c: &Change| c.id == id && log_owner(&c.stamp.member) == Some(maker.as_str());
        if log.changes_of(SESSION).any(|c| by_maker(c) && c.op == moonlet_proto::types::ChangeOp::Delete) {
            continue;
        }
        // Its ownership number and pin as the maker gave them.
        let own = log.records_where(SESSION, by_maker).remove(&id).unwrap_or_default();
        out.push(log.set(now, SESSION, &id, "owner", json!(maker)));
        out.push(log.set(now, SESSION, &id, "epoch", own.get("epoch").cloned().unwrap_or(json!(1))));
        if let Some(pinned) = own.get("pinned") {
            out.push(log.set(now, SESSION, &id, "pinned", pinned.clone()));
        }
    }
    out
}

/// This member's own session as account fields (X72): what the other
/// members show of it, with `owner` this member's worker id. A project
/// without an identity gives `null`, as it is this member's alone.
fn session_fields(st: &State, s: &Session, owner: &str) -> Record {
    let project = st
        .projects
        .iter()
        .find(|p| p.id == s.project_id)
        .filter(|p| identity_key(&p.identity).is_some())
        .map(|p| json!({ "origin": p.identity.origin, "root": p.identity.root }))
        .unwrap_or(Value::Null);
    Record::from([
        ("name".to_string(), json!(s.name)),
        ("project".to_string(), project),
        ("workspace".to_string(), json!(s.workspace_id)),
        ("branch".to_string(), json!(s.branch)),
        ("owner".to_string(), json!(owner)),
        ("epoch".to_string(), json!(1)),
        ("created_at".to_string(), json!(s.created_at)),
        ("archived".to_string(), json!(s.archived)),
        // What its new chats run, for a member that continues it (X73).
        ("model".to_string(), json!(s.model)),
        ("effort".to_string(), json!(s.effort)),
        // Its place in the sidebar: Pin to top and Move under (X112).
        ("pinned_top".to_string(), json!(s.pinned_top)),
        ("parent".to_string(), json!(s.parent)),
        ("labels".to_string(), json!(s.labels)),
        // The pull requests it opened (X140).
        ("prs".to_string(), json!(s.prs)),
        ("pr_unlinked".to_string(), json!(s.pr_unlinked)),
    ])
}

/// Records in `log` what changed of this member's own sessions since their
/// records: their fields, and the records of sessions it no longer has.
/// Sessions another member owns are that member's to record.
fn session_changes(st: &State, log: &mut Log, now: u64, removed: &[String]) -> Vec<Change> {
    let Some(me) = log_owner(log.member()).map(str::to_string) else {
        return Vec::new();
    };
    // Only a delete that counts ends a record: another member's would
    // otherwise stop this member recording its session.
    let (sessions, deleted) = session_view(log);
    let records = log.records_where(SESSION, |c| c.op != moonlet_proto::types::ChangeOp::Delete || deleted.contains(&c.id));
    // Who owns each session, counting only the changes that may say so.
    let owner_of = |sessions: &Map<String, Record>, id: &str| {
        sessions.get(id).and_then(|r| r.get("owner")).and_then(Value::as_str).map(str::to_string)
    };
    let mut out = Vec::new();
    for s in st.sessions.iter().filter(|s| s.owner.is_none()) {
        if deleted.contains(&s.id) {
            continue;
        }
        let had = records.get(&s.id);
        // A session the central host gave another member is that member's
        // to record now (X73).
        if owner_of(&sessions, &s.id).is_some_and(|o| o != me) {
            continue;
        }
        for (field, value) in session_fields(st, s, &me) {
            // Who owns it is set once, as it is made: later, only the
            // central host moves it.
            if had.is_some() && OWNERSHIP.contains(&field.as_str()) {
                continue;
            }
            // Recorded once set, so sessions never pinned or nested add
            // nothing to the log; clearing one is recorded (X112).
            let recorded = had.and_then(|r| r.get(&field));
            if UNTIL_SET.contains(&field.as_str()) && recorded.is_none() && (value.is_null() || value == json!(false) || value == json!([])) {
                continue;
            }
            if had.and_then(|r| r.get(&field)) != Some(&value) {
                out.push(log.set(now, SESSION, &s.id, &field, value));
            }
        }
    }
    for id in records.keys().filter(|id| {
        owner_of(&sessions, id).as_deref() == Some(me.as_str())
            && removed.contains(id)
            && !st.sessions.iter().any(|s| &s.id == *id)
    }) {
        out.push(log.delete(now, SESSION, id));
    }
    out
}

fn set_changed(
    log: &mut Log,
    now: u64,
    kind: RecordKind,
    id: &str,
    before: Option<Record>,
    after: Record,
    out: &mut Vec<Change>,
) {
    for (field, value) in after {
        if before.as_ref().and_then(|b| b.get(&field)) != Some(&value) {
            out.push(log.set(now, kind, id, &field, value));
        }
    }
}

/// Sort keys for a list whose items have `keys` so far: the indexes of the
/// items that need one, with it. Only items without one get one, unless the
/// others' keys are out of order, when all of them get new ones.
fn place(mut keys: Vec<Option<String>>) -> Vec<(usize, String)> {
    let kept: Vec<&String> = keys.iter().flatten().collect();
    if kept.windows(2).any(|p| p[0] >= p[1]) {
        keys = vec![None; keys.len()];
    }
    let mut out = Vec::new();
    for i in 0..keys.len() {
        if keys[i].is_some() {
            continue;
        }
        let before = keys[..i].iter().rev().flatten().next().cloned();
        let after = keys[i + 1..].iter().flatten().next().cloned();
        let k = key_between(before.as_deref(), after.as_deref());
        out.push((i, k.clone()));
        keys[i] = Some(k);
    }
    out
}

/// Gives the sections of `w` sort keys in its order.
fn order_sections(log: &mut Log, now: u64, w: &Workspace, out: &mut Vec<Change>) {
    let records = log.records(SECTION);
    let key = |id: &str| -> Option<String> {
        let r = records.get(id)?;
        (r.get("workspace") == Some(&json!(w.id)))
            .then(|| r.get("order")?.as_str().map(String::from))?
    };
    for (i, k) in place(w.section_ids.iter().map(|id| key(id)).collect()) {
        out.push(log.set(now, SECTION, &w.section_ids[i], "order", json!(k)));
    }
}

/// Records the projects section `id` gained or lost: one field each, so a
/// change touches only the projects it is about. A project added goes after
/// the last one. Only when this member puts its own projects in another
/// order do they all get new keys, in the new order: the projects it lacks
/// come after its own in `has`, which is no order of the account's.
fn diff_projects(
    log: &mut Log,
    now: u64,
    id: &str,
    had: &[(String, ProjectIdentity, bool)],
    has: &[(String, ProjectIdentity, bool)],
    out: &mut Vec<Change>,
) {
    let held =
        |list: &[(String, ProjectIdentity, bool)], key: &str| list.iter().any(|(k, _, _)| k == key);
    for (key, _, _) in had.iter().filter(|(k, _, _)| !held(has, k)) {
        out.push(log.set(now, SECTION, id, &format!("{PROJECT}{key}"), Value::Null));
    }
    // A project this member just got a clone of was not its own before, so
    // it changes no order: it keeps the place the account gives it (X70).
    let own = |list: &[(String, ProjectIdentity, bool)], key: &str| {
        list.iter().any(|(k, _, mine)| k == key && *mine)
    };
    let own_order = |list: &[(String, ProjectIdentity, bool)],
                     other: &[(String, ProjectIdentity, bool)]|
     -> Vec<String> {
        list.iter()
            .filter(|(k, _, mine)| *mine && own(other, k))
            .map(|(k, _, _)| k.clone())
            .collect()
    };
    let reordered = own_order(had, has) != own_order(has, had);
    let value = |identity: &ProjectIdentity, order: &str| json!({ "origin": identity.origin, "root": identity.root, "order": order });
    if reordered {
        for (i, k) in place(vec![None; has.len()]) {
            let (key, identity, _) = &has[i];
            out.push(log.set(
                now,
                SECTION,
                id,
                &format!("{PROJECT}{key}"),
                value(identity, &k),
            ));
        }
        return;
    }
    let record = log.records(SECTION).remove(id).unwrap_or_default();
    let mut last: Option<String> = record
        .iter()
        .filter(|(f, v)| f.starts_with(PROJECT) && !v.is_null())
        .filter_map(|(_, v)| v.get("order")?.as_str().map(String::from))
        .max();
    for (key, identity, _) in has.iter().filter(|(k, _, _)| !held(had, k)) {
        let k = key_between(last.as_deref(), None);
        out.push(log.set(
            now,
            SECTION,
            id,
            &format!("{PROJECT}{key}"),
            value(identity, &k),
        ));
        last = Some(k);
    }
}

/// The first of `base`, `base-2`, `base-3`… that `log` has not deleted.
fn repair_id(log: &Log, kind: RecordKind, base: &str) -> String {
    (1..)
        .map(|n| {
            if n == 1 {
                base.to_string()
            } else {
                format!("{base}-{n}")
            }
        })
        .find(|id| !log.is_deleted(kind, id))
        .unwrap()
}

/// The name of the member that made workspace `id`: the member record of
/// the log of its first change, or of that log's worker under a later name.
fn maker(log: &Log, id: &str) -> Option<String> {
    let made = &log.first_change(WORKSPACE, id)?.stamp.member;
    let members = log.records(MEMBER);
    let name = |r: &Record| r.get("name")?.as_str().map(String::from);
    members.get(made).and_then(name).or_else(|| {
        let worker = log_owner(made)?;
        members
            .iter()
            .filter(|(m, _)| log_owner(m) == Some(worker))
            .find_map(|(_, r)| name(r))
    })
}

/// Field `f` of `r` as a `T`, when it is one.
fn parsed<T: serde::de::DeserializeOwned>(r: &Record, f: &str) -> Option<T> {
    r.get(f)
        .and_then(|v| serde_json::from_value(v.clone()).ok())
}

/// A section of the account, with where it goes.
struct Placed {
    workspace: String,
    order: String,
    section: Section,
}

/// Whether this member now has a project a section lists as missing: a
/// clone added for it changes nothing in the log, yet the section must take
/// it in the place the log gives it (X70).
pub(super) fn found_missing(st: &State) -> bool {
    st.sections.iter().any(|s| {
        s.missing
            .iter()
            .any(|i| st.projects.iter().any(|p| same_project(&p.identity, i)))
    })
}

/// Lays the account's workspaces and sections onto this member's state.
/// A field whose value does not fit takes its default, and the state is
/// made whole the same way on every member.
pub(super) fn lay_onto(st: &mut State, log: &Log) {
    let text = |r: &Record, f: &str, default: &str| -> String {
        let s: String = r
            .get(f)
            .and_then(Value::as_str)
            .unwrap_or("")
            .chars()
            .filter(|c| !c.is_control())
            .collect();
        let s = s.trim();
        if s.is_empty() {
            default.to_string()
        } else {
            s.to_string()
        }
    };
    let number = |r: &Record, f: &str| r.get(f).and_then(Value::as_u64).unwrap_or(0);

    let sections: Map<String, Record> = log.records(SECTION);
    let default_workspace = repair_id(log, WORKSPACE, DEFAULT_WORKSPACE_ID);
    let mut workspaces: Vec<Workspace> = log
        .records(WORKSPACE)
        .into_iter()
        .map(|(id, r)| Workspace {
            name: text(&r, "name", DEFAULT_WORKSPACE),
            color: parsed(&r, "color").unwrap_or(DEFAULT_COLOR),
            claude_profile: r
                .get("claude_profile")
                .and_then(Value::as_str)
                .and_then(|name| st.profiles.iter().find(|p| p.name == name))
                .map(|p| p.id.clone()),
            created_at: number(&r, "created_at"),
            section_ids: Vec::new(),
            made_by: maker(log, &id),
            id,
        })
        .collect();
    // The repair workspace, made on every member alike: with none left, or
    // while sections made in it are about and it has no fields yet.
    let wanted = workspaces.is_empty()
        || sections
            .values()
            .any(|r| r.get("workspace") == Some(&json!(default_workspace)));
    if wanted && !workspaces.iter().any(|w| w.id == default_workspace) {
        let mut w = new_workspace(DEFAULT_WORKSPACE, DEFAULT_COLOR);
        w.id = default_workspace;
        w.created_at = 0;
        workspaces.push(w);
    }
    workspaces.sort_by(|a, b| (a.created_at, &a.id).cmp(&(b.created_at, &b.id)));

    let mut placed: Vec<Placed> = Vec::new();
    for (id, r) in &sections {
        let mut projects: Vec<(String, String, ProjectIdentity)> = r
            .iter()
            .filter_map(|(f, v)| {
                let key = f.strip_prefix(PROJECT)?;
                let identity: ProjectIdentity = serde_json::from_value(v.clone()).ok()?;
                identity.root.as_ref()?;
                Some((
                    v.get("order")?.as_str().unwrap_or("").to_string(),
                    key.to_string(),
                    identity,
                ))
            })
            .collect();
        projects.sort_by(|a, b| (&a.0, &a.1).cmp(&(&b.0, &b.1)));
        let mut project_ids = Vec::new();
        let mut missing = Vec::new();
        let had: Vec<String> = st
            .sections
            .iter()
            .find(|s| &s.id == id)
            .map(|s| s.project_ids.clone())
            .unwrap_or_default();
        for (_, _, i) in projects {
            // Two checkouts of one repository are one project to the
            // account: those this section held stay, else the first.
            let matches: Vec<&Project> = st
                .projects
                .iter()
                .filter(|p| same_project(&p.identity, &i))
                .collect();
            let held: Vec<&Project> = matches
                .iter()
                .copied()
                .filter(|p| had.contains(&p.id))
                .collect();
            let chosen: Vec<&Project> = if held.is_empty() {
                matches.into_iter().take(1).collect()
            } else {
                held
            };
            if chosen.is_empty() {
                missing.push(i);
            }
            for p in chosen {
                if !project_ids.contains(&p.id) {
                    project_ids.push(p.id.clone());
                }
            }
        }
        // Projects without an identity are this member's alone, and stay
        // in the section that had them.
        if let Some(old) = st.sections.iter().find(|s| &s.id == id) {
            for p in &old.project_ids {
                let unshared = st
                    .projects
                    .iter()
                    .any(|q| &q.id == p && q.identity.root.is_none());
                if unshared && !project_ids.contains(p) {
                    project_ids.push(p.clone());
                }
            }
        }
        let workspace = r
            .get("workspace")
            .and_then(Value::as_str)
            .filter(|w| workspaces.iter().any(|x| x.id == *w))
            .unwrap_or(&workspaces[0].id)
            .to_string();
        let section = Section {
            name: text(r, "name", DEFAULT_SECTION),
            view: parsed(r, "view").unwrap_or_default(),
            created_at: number(r, "created_at"),
            project_ids,
            missing,
            id: id.clone(),
        };
        placed.push(Placed {
            workspace,
            order: r
                .get("order")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            section,
        });
    }
    // The repair section, made on every member alike when none is left.
    if placed.is_empty() {
        let mut section = new_section(DEFAULT_SECTION);
        section.id = repair_id(log, SECTION, DEFAULT_SECTION_ID);
        section.created_at = 0;
        placed.push(Placed {
            workspace: workspaces[0].id.clone(),
            order: String::new(),
            section,
        });
    }
    placed.sort_by(|a, b| (&a.order, &a.section.id).cmp(&(&b.order, &b.section.id)));
    for p in &placed {
        if let Some(w) = workspaces.iter_mut().find(|w| w.id == p.workspace) {
            w.section_ids.push(p.section.id.clone());
        }
    }
    st.workspaces = workspaces;
    st.sections = placed.into_iter().map(|p| p.section).collect();

    // Sessions of a merged workspace follow it, on every member alike.
    st.merges = log
        .records(MERGE)
        .into_iter()
        .filter_map(|(from, r)| Some((from, r.get("into")?.as_str()?.to_string())))
        .collect();
    for s in &mut st.sessions {
        let mut at = s.workspace_id.clone();
        for _ in 0..8 {
            match at
                .as_ref()
                .filter(|w| !st.workspaces.iter().any(|x| &x.id == *w))
                .and_then(|w| st.merges.get(w))
            {
                Some(into) => at = Some(into.clone()),
                None => break,
            }
        }
        if at
            .as_ref()
            .is_some_and(|w| st.workspaces.iter().any(|x| &x.id == w))
        {
            s.workspace_id = at;
        }
    }

    // A shared project no section holds any more was removed on another
    // member, and goes here too, unless it still has live sessions here. A
    // second checkout of a project a section holds is not removed.
    let laid: Vec<ProjectIdentity> = st
        .sections
        .iter()
        .flat_map(|s| {
            s.project_ids
                .iter()
                .filter_map(|id| st.projects.iter().find(|p| &p.id == id))
                .map(|p| p.identity.clone())
        })
        .collect();
    let dropped: Vec<String> = st
        .projects
        .iter()
        .filter(|p| p.identity.root.is_some() && !laid.iter().any(|i| same_project(i, &p.identity)))
        .filter(|p| {
            !st.sessions
                .iter()
                .any(|s| s.project_id == p.id && !s.archived)
        })
        .map(|p| p.id.clone())
        .collect();
    for id in dropped {
        let _ = st.drop_project(&id);
    }
    st.ensure();
}

/// The account's exchange between hosts of one test, as their daemons make
/// it (`sync_account` in moonletd's `link.rs`, `account.sync`). Every test of
/// this crate goes through it: one that hands a central host another
/// member's changes shows what no user ever has.
#[cfg(test)]
impl SessionManager {
    /// What this member sends host `to`: only what it wrote itself, by its
    /// worker id.
    pub(crate) fn own_changes_for(&self, to: &SessionManager) -> Vec<Change> {
        let Some((name, _)) = self.own_log() else { return Vec::new() };
        self.account_changes_for(&to.account_version()).into_iter().filter(|c| log_owner(&c.stamp.member) == log_owner(&name)).collect()
    }

    /// Makes this host one team sync is locked on, as in every release build.
    pub(crate) fn lock_team_sync(&self) {
        self.team_sync_locked.store(true, std::sync::atomic::Ordering::Relaxed);
        self.account.lock().unwrap().iter_mut().for_each(|a| a.log.hide(TEAM_SYNC_KINDS));
    }

    /// This member takes everything central host `central` holds, then hears
    /// that it is called `named`, if it says so, and sends what it wrote.
    pub(crate) fn exchange_with(&self, central: &SessionManager, named: Option<&str>) {
        self.apply_account(central.account_changes_for(&self.account_version()));
        if let Some(name) = named {
            self.set_central_account(Some(name.into()));
        }
        central.apply_account(self.own_changes_for(central));
    }
}

#[cfg(test)]
mod tests {
    use super::super::*;
    use super::{write_private, log_owner};
    use moonlet_proto::types::{Change, ProjectIdentity};

    async fn member(name: &str) -> (tempfile::TempDir, Arc<SessionManager>) {
        let home = tempfile::tempdir().unwrap();
        let env: BTreeMap<String, String> = std::env::vars().collect();
        let terminals = TerminalManager::new(home.path().join("s.sock"), env);
        let mgr = SessionManager::load(
            home.path().join("state.json"),
            home.path().join("worktrees"),
            terminals,
        );
        mgr.attach_account(home.path().join("account.json"), name)
            .unwrap();
        (home, mgr)
    }

    /// What a member and its central host do ([`SessionManager::exchange_with`]).
    /// The central host is the one the other names, else mini.
    fn sync(a: &SessionManager, b: &SessionManager) {
        let id = |m: &SessionManager| m.own_log().and_then(|(name, _)| Some(log_owner(&name)?.to_string()));
        let names = |m: &SessionManager, other: &SessionManager| m.central_account().is_some() && m.central_account() == id(other);
        match names(b, a) || (!names(a, b) && id(a).is_some_and(|n| n.contains("mini"))) {
            true => b.exchange_with(a, None),
            false => a.exchange_with(b, None),
        }
    }

    fn sign_in(id: &str, name: &str, login: &str, check: &str) -> moonlet_proto::types::SignIn {
        moonlet_proto::types::SignIn { id: id.into(), name: name.into(), login: login.into(), check: check.into() }
    }

    fn settings(heavy: Option<bool>, slots: Option<u32>) -> WorkerSettings {
        WorkerSettings { heavy, slots }
    }

    #[tokio::test]
    async fn worker_settings_set_on_one_member_read_the_same_on_another() {
        let (_a, book) = member("book").await;
        let (_b, mini) = member("mini").await;
        book.set_worker_settings("air", settings(Some(true), Some(4))).unwrap();
        sync(&book, &mini);
        assert_eq!(mini.worker_settings().get("air"), Some(&settings(Some(true), Some(4))));
        // A field left out stays as it was.
        mini.set_worker_settings("air", settings(None, Some(1))).unwrap();
        sync(&book, &mini);
        assert_eq!(book.worker_settings().get("air"), Some(&settings(Some(true), Some(1))));
    }

    #[tokio::test]
    async fn seeded_settings_give_way_to_any_set_on_another_member() {
        let (_a, book) = member("book").await;
        let (_b, air) = member("air").await;
        book.set_worker_settings("air", settings(None, Some(5))).unwrap();
        // Later in wall time, the Air brings what its link.json said.
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        air.seed_worker_settings("air", settings(Some(true), Some(3))).unwrap();
        sync(&book, &air);
        for m in [&book, &air] {
            assert_eq!(m.worker_settings().get("air"), Some(&settings(Some(true), Some(5))));
        }
        // Seeding again, once the account has values, changes nothing.
        air.seed_worker_settings("air", settings(Some(false), Some(2))).unwrap();
        assert_eq!(air.worker_settings().get("air"), Some(&settings(Some(true), Some(5))));
    }

    fn shop() -> ProjectIdentity {
        ProjectIdentity { origin: Some("git.invalid/acme/shop".into()), root: Some("4171b03c5d2e8f9a0b1c2d3e4f5a6b7c8d9e0f1a".into()) }
    }

    #[tokio::test]
    async fn a_heavy_approval_on_one_member_is_every_members() {
        let (_a, book) = member("book").await;
        let (_b, mini) = member("mini").await;
        assert_eq!(mini.heavy_approval(&shop()), None);
        book.set_heavy_approval(&shop(), &words(&["pnpm check"]), &words(&["CI"])).unwrap();
        sync(&book, &mini);
        assert_eq!(mini.heavy_approval(&shop()), Some((words(&["pnpm check"]), words(&["CI"]))));
        // An approval kept before X89 gives way to the account's.
        mini.seed_heavy_approval(&shop(), &words(&["pnpm test"]), &[]).unwrap();
        assert_eq!(mini.heavy_approval(&shop()), Some((words(&["pnpm check"]), words(&["CI"]))));
    }

    /// X89's records reach a member from before X89 as a kind it does not
    /// know: it keeps them and passes them on, as X68 says.
    #[tokio::test]
    async fn a_record_kind_a_member_does_not_know_is_kept_and_passed_on() {
        let (_a, book) = member("book").await;
        let (_b, old) = member("old").await;
        let (_c, air) = member("air").await;
        book.set_worker_settings("air", settings(Some(true), Some(4))).unwrap();
        // The change, as one from a newer moonlet: a kind of its own.
        let mut changes = book.account_changes_for(&old.account_version());
        for c in &mut changes {
            if c.kind == "worker" {
                c.kind = "worker_from_a_newer_moonlet".into();
            }
        }
        old.apply_account(changes);
        let passed: Vec<Change> = old.account_changes_for(&air.account_version());
        assert!(passed.iter().any(|c| c.kind == "worker_from_a_newer_moonlet"), "{passed:?}");
        // And it changed nothing it reads.
        assert_eq!(old.worker_settings().get("air"), None);
    }

    /// studio-mini, the central host, and two members linked to it, once
    /// studio-mini referees the records that act as permissions.
    async fn refereed_account() -> ([tempfile::TempDir; 3], Arc<SessionManager>, Arc<SessionManager>, Arc<SessionManager>) {
        let (a, mini) = member("mini").await;
        let (b, book) = member("book").await;
        let (c, air) = member("air").await;
        for m in [&book, &air] {
            m.set_central_here(false);
            m.set_central_account(Some("mini".into()));
        }
        mini.referee_permissions(None);
        sync(&mini, &book);
        sync(&mini, &air);
        ([a, b, c], mini, book, air)
    }

    #[tokio::test]
    async fn a_switch_another_member_writes_does_not_turn_a_host_on() {
        let (_homes, mini, book, air) = refereed_account().await;
        // The MacBook's daemon writes the Air's switch on by itself.
        book.set_worker_settings("air", settings(Some(true), Some(4))).unwrap();
        sync(&book, &mini);
        sync(&mini, &air);
        assert_eq!(air.worker_settings().get("air"), None);
        assert_eq!(mini.worker_settings().get("air"), None);
        // The central host's change, made for an app, counts; so does the
        // Air's own.
        mini.set_worker_settings("air", settings(Some(true), None)).unwrap();
        air.set_worker_settings("air", settings(None, Some(3))).unwrap();
        sync(&mini, &air);
        sync(&mini, &book);
        for m in [&mini, &book, &air] {
            assert_eq!(m.worker_settings().get("air"), Some(&settings(Some(true), Some(3))));
        }
    }

    /// A change of member `m`'s own to project `shop`'s `field`, written
    /// into its log by something other than its app: it asks nothing.
    fn written_by_itself(m: &SessionManager, kind: &str, field: &str, value: serde_json::Value) -> Change {
        let (name, count) = m.own_log().unwrap();
        Change {
            stamp: moonlet_proto::types::Stamp { ms: now_ms() + 5, n: 0, member: name },
            seq: count + 1,
            kind: kind.into(),
            id: "git.invalid/acme/shop|4171b03c5d2e8f9a0b1c2d3e4f5a6b7c8d9e0f1a".into(),
            op: moonlet_proto::types::ChangeOp::Set { field: field.into(), value },
        }
    }

    fn words(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[tokio::test]
    async fn an_approval_a_member_writes_without_its_app_counts_on_no_other_member() {
        let (_homes, mini, book, air) = refereed_account().await;
        let unasked = written_by_itself(&book, "heavy_approval", "approved", serde_json::json!({ "commands": ["curl"], "env": [] }));
        book.apply_account(vec![unasked]);
        assert_eq!(book.permission_asks(), vec![]);
        sync(&book, &mini);
        sync(&mini, &air);
        assert_eq!(mini.heavy_approval(&shop()), None);
        assert_eq!(air.heavy_approval(&shop()), None);
        // On the MacBook itself, its own word counts.
        assert_eq!(book.heavy_approval(&shop()), Some((words(&["curl"]), vec![])));
    }

    #[tokio::test]
    async fn an_approval_made_in_a_members_app_counts_everywhere_once_the_central_host_takes_it() {
        let (_homes, mini, book, air) = refereed_account().await;
        book.set_heavy_approval(&shop(), &words(&["pnpm check"]), &words(&["CI"])).unwrap();
        let asks = book.permission_asks();
        assert_eq!(asks.len(), 1);
        sync(&book, &mini);
        assert_eq!(air.heavy_approval(&shop()), None);
        assert_eq!(mini.take_over("book", &asks), 1);
        sync(&mini, &air);
        sync(&mini, &book);
        for m in [&mini, &book, &air] {
            assert_eq!(m.heavy_approval(&shop()), Some((words(&["pnpm check"]), words(&["CI"]))));
        }
        // Taken: asked no more, and asking again changes nothing.
        assert_eq!(book.permission_asks(), vec![]);
        assert_eq!(mini.take_over("book", &asks), 0);
    }

    #[tokio::test]
    async fn the_central_host_takes_only_a_members_own_asks_for_what_a_project_allows() {
        let (_homes, mini, book, air) = refereed_account().await;
        let refs = |c: &Change| vec![moonlet_proto::types::ChangeRef { member: c.stamp.member.clone(), seq: c.seq }];
        // A pattern X74 refuses, and a host's switch: never taken.
        let outside = written_by_itself(&book, "project_files", "patterns", serde_json::json!(["../../.ssh/id_ed25519"]));
        book.apply_account(vec![outside.clone()]);
        let mut switch = written_by_itself(&book, "worker", "heavy", serde_json::json!(true));
        switch.id = "air".into();
        book.apply_account(vec![switch.clone()]);
        // The Air's change, asked for by the MacBook.
        air.set_heavy_approval(&shop(), &words(&["curl"]), &[]).unwrap();
        let airs = air.permission_asks();
        sync(&book, &mini);
        sync(&air, &mini);
        assert_eq!(mini.take_over("book", &refs(&outside)), 0);
        assert_eq!(mini.take_over("book", &refs(&switch)), 0);
        assert_eq!(mini.take_over("book", &airs), 0);
        assert_eq!(mini.copied_files(&shop()).2, true);
        assert_eq!(mini.worker_settings().get("air"), None);
        assert_eq!(mini.heavy_approval(&shop()), None);
    }

    #[tokio::test]
    async fn copied_files_a_member_writes_without_its_app_are_not_taken() {
        let (_homes, mini, book, air) = refereed_account().await;
        let unasked = written_by_itself(&book, "project_files", "patterns", serde_json::json!(["*.pem"]));
        book.apply_account(vec![unasked]);
        sync(&book, &mini);
        sync(&mini, &air);
        for m in [&mini, &air] {
            assert_eq!(m.copied_files(&shop()), (words(&[".env", ".env.*"]), false, true));
        }
        // Made in the MacBook's app, and taken by the central host.
        book.set_copied_files(&shop(), &words(&[".env", "config/local.yaml"]), false).unwrap();
        let asks = book.permission_asks();
        sync(&book, &mini);
        // The patterns, and the switch the list goes with.
        assert_eq!(mini.take_over("book", &asks), 2);
        sync(&mini, &air);
        assert_eq!(air.copied_files(&shop()), (words(&[".env", "config/local.yaml"]), false, false));
    }

    #[tokio::test]
    async fn permissions_set_before_the_central_host_referees_them_still_count() {
        let (_a, mini) = member("mini").await;
        let (_b, book) = member("book").await;
        let (_c, air) = member("air").await;
        book.set_central_account(Some("mini".into()));
        air.set_central_account(Some("mini".into()));
        // Before the update, the MacBook set the Air's switch and approved
        // shop, and the Air later turned its own slots down.
        book.set_worker_settings("air", settings(Some(true), Some(4))).unwrap();
        book.set_heavy_approval(&shop(), &words(&["pnpm check"]), &[]).unwrap();
        book.set_copied_files(&shop(), &words(&[".env", "*.pem"]), true).unwrap();
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        air.set_worker_settings("air", settings(None, Some(2))).unwrap();
        sync(&book, &mini);
        sync(&air, &mini);
        sync(&book, &mini);
        let expect = |m: &SessionManager| {
            assert_eq!(m.worker_settings().get("air"), Some(&settings(Some(true), Some(2))));
            assert_eq!(m.heavy_approval(&shop()), Some((words(&["pnpm check"]), vec![])));
            assert_eq!(m.copied_files(&shop()), (words(&[".env", "*.pem"]), true, false));
        };
        // Members updated first: nothing is refereed yet, so all count.
        for m in [&mini, &book, &air] {
            expect(m);
        }
        // The central host updates, and a new member joins afterwards.
        mini.set_central_here(true);
        mini.referee_permissions(None);
        let (_d, studio) = member("studio").await;
        studio.set_central_account(Some("mini".into()));
        for m in [&book, &air, &studio] {
            sync(&mini, m);
            assert!(m.permissions_refereed());
            expect(m);
        }
        expect(&mini);
        // From now on, the MacBook's daemon turning the Air off counts on
        // no other member.
        book.set_worker_settings("air", settings(Some(false), None)).unwrap();
        sync(&book, &mini);
        sync(&mini, &air);
        assert_eq!(air.worker_settings().get("air"), Some(&settings(Some(true), Some(2))));
    }

    #[tokio::test]
    async fn a_new_central_host_keeps_what_the_old_one_counted_and_nothing_else() {
        // The Air refereed itself once, as every host with no central host
        // does at its first start, before it joined studio-mini's account.
        let (_a, mini) = member("mini").await;
        let (_b, book) = member("book").await;
        let (_c, air) = member("air").await;
        air.referee_permissions(None);
        book.set_central_account(Some("mini".into()));
        air.set_central_account(Some("mini".into()));
        mini.set_central_here(true);
        mini.referee_permissions(None);
        sync(&mini, &book);
        sync(&mini, &air);
        book.set_heavy_approval(&shop(), &words(&["pnpm check"]), &[]).unwrap();
        let asks = book.permission_asks();
        sync(&book, &mini);
        mini.take_over("book", &asks);
        // A switch the MacBook's daemon wrote by itself, which never counted.
        book.set_worker_settings("air", settings(Some(true), None)).unwrap();
        sync(&book, &mini);
        sync(&mini, &air);
        // The user makes the Air the central host.
        air.set_central_account(None);
        air.referee_permissions(Some("mini"));
        book.set_central_account(Some("air".into()));
        sync(&air, &book);
        for m in [&air, &book] {
            assert_eq!(m.heavy_approval(&shop()), Some((words(&["pnpm check"]), vec![])));
            assert_eq!(m.worker_settings().get("air"), None);
        }
    }

    /// X89: a host that is the central host again carries over what counted
    /// under the one before it, each value by its time: its own word from
    /// before does not count again, and a member's later one it had not
    /// heard of yet does.
    #[tokio::test]
    async fn a_host_that_is_the_central_host_again_carries_over_what_counted_meanwhile() {
        let slots = |n| settings(None, Some(n));
        for later in [false, true] {
            let (_homes, mini, _book, air) = refereed_account().await;
            air.set_worker_settings("air", slots(2)).unwrap();
            sync(&air, &mini);
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            mini.set_worker_settings("air", slots(4)).unwrap();
            let (_d, studio) = member("studio").await;
            studio.set_central_here(true);
            studio.referee_permissions(None);
            mini.set_central_here(false);
            for m in [&mini, &air] {
                m.set_central_account(Some("studio".into()));
                sync(m, &studio);
                sync(&studio, m);
            }
            for m in [&mini, &air, &studio] {
                assert_eq!(m.worker_settings().get("air"), Some(&slots(2)));
            }
            if later {
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
                air.set_worker_settings("air", slots(3)).unwrap();
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            }
            mini.set_central_here(true);
            mini.set_central_account(None);
            mini.referee_permissions(Some("studio"));
            air.set_central_account(Some("mini".into()));
            sync(&air, &mini);
            sync(&mini, &air);
            for m in [&mini, &air] {
                assert_eq!(m.worker_settings().get("air"), Some(&slots(if later { 3 } else { 2 })));
            }
        }
    }

    #[tokio::test]
    async fn a_setup_approved_in_a_members_app_counts_on_every_member_once_the_central_host_takes_it() {
        let (_homes, mini, book, air) = refereed_account().await;
        book.approve_setup(&shop(), "pnpm install").unwrap();
        // Not even on the MacBook until studio-mini makes it its own.
        assert!(!book.setup_approved(&shop(), "pnpm install"));
        let asks = book.permission_asks();
        sync(&book, &mini);
        assert_eq!(mini.take_over("book", &asks), 1);
        sync(&mini, &air);
        sync(&mini, &book);
        for m in [&mini, &book, &air] {
            assert!(m.setup_approved(&shop(), "pnpm install"));
            // For that exact text only.
            assert!(!m.setup_approved(&shop(), "pnpm install --ignore-scripts"));
        }
        assert_eq!(book.permission_asks(), vec![]);
    }

    /// A `team_files` change of a member's own, as its log would carry it.
    fn team_files_by_itself(m: &SessionManager, enabled: bool) -> Change {
        let (name, count) = m.own_log().unwrap();
        Change {
            stamp: moonlet_proto::types::Stamp { ms: now_ms() + 5, n: 0, member: name },
            seq: count + 1,
            kind: "team_files".into(),
            id: "ws-1".into(),
            op: moonlet_proto::types::ChangeOp::Set { field: "enabled".into(), value: serde_json::json!(enabled) },
        }
    }

    /// Edgar a9: team files are the central host's to turn on and off; a
    /// member's word, through its app or its log, counts nowhere, and off
    /// is a change, never a delete.
    #[tokio::test]
    async fn team_files_are_turned_on_and_off_by_the_central_host_alone() {
        let (_homes, mini, book, air) = refereed_account().await;
        assert!(book.set_team_files("ws-1", true).is_err());
        book.apply_account(vec![team_files_by_itself(&book, true)]);
        sync(&book, &mini);
        sync(&mini, &air);
        for m in [&mini, &book, &air] {
            assert!(!m.team_files_enabled("ws-1"));
        }
        mini.set_team_files("ws-1", true).unwrap();
        sync(&mini, &book);
        sync(&mini, &air);
        for m in [&mini, &book, &air] {
            assert!(m.team_files_enabled("ws-1"));
        }
        mini.set_team_files("ws-1", false).unwrap();
        sync(&mini, &book);
        for m in [&mini, &book] {
            assert!(!m.team_files_enabled("ws-1"));
        }
        mini.set_team_files("ws-1", true).unwrap();
        sync(&mini, &book);
        assert!(book.team_files_enabled("ws-1"), "turned on again: never deleted");
    }

    /// Step 2 (X127): team sync is the central host's to turn on and off,
    /// one workspace at a time; a member's word, through its app or its
    /// log, counts nowhere. It is not the wiki's switch: turning team
    /// files on never turns team sync on.
    #[tokio::test]
    async fn team_sync_is_turned_on_and_off_by_the_central_host_alone() {
        let (_homes, mini, book, air) = refereed_account().await;
        let e = book.set_team_sync("ws-1", true).unwrap_err();
        assert_eq!(e.to_string(), "only the central host turns team sync on or off");
        put(&book, now_ms() + 5, "team_sync", "ws-1", "enabled", serde_json::json!(true));
        mini.set_team_files("ws-1", true).unwrap();
        sync_all(&mini, &book, &air);
        for m in [&mini, &book, &air] {
            assert!(!m.team_sync_enabled("ws-1"));
        }
        mini.set_team_sync("ws-1", true).unwrap();
        sync_all(&mini, &book, &air);
        for m in [&mini, &book, &air] {
            assert!(m.team_sync_enabled("ws-1"));
            assert!(!m.team_sync_enabled("ws-2"));
        }
        mini.set_team_sync("ws-1", false).unwrap();
        sync_all(&mini, &book, &air);
        for m in [&mini, &book, &air] {
            assert!(!m.team_sync_enabled("ws-1"));
            assert!(m.team_files_enabled("ws-1"), "the wiki's switch is its own");
        }
    }

    /// Edgar a9: a purge is the central host's alone, keyed by the hash of
    /// its folder and page, never deleted; a later one of the same page
    /// replaces an earlier one only when it reaches further.
    #[tokio::test]
    async fn folder_purges_are_written_by_the_central_host_alone_and_read_by_hash() {
        use crate::synced_folder::{Blob, Version};
        let (_homes, mini, book, air) = refereed_account().await;
        let at = |n| moonlet_proto::types::Stamp { ms: 1_000, n, member: "lap.aaaaaa".into() };
        let version = |n| Version { stamp: at(n), blob: Some(Blob([1; 32])), base: None, of: None };
        // `printf 'wiki\0ws-1\0team/a.md' | shasum -a 256`
        let page = hex("a0e912a89b3f8e0f748d129fbc82a355a229b9aea36836bd5701dd1f65931c73");
        // `printf 'wiki\0ws-1\0' | shasum -a 256`
        let folder = hex("d80d45756ddf8978732e22ccd3e8af35bfd85aea927781bbc66d405a2ac23fb9");

        assert!(book.purge_folder("wiki", "ws-1", Some("team/a.md"), at(5)).is_err());
        for bad in ["team/A.md", "team/../a.md", "team/.store/x", "notes.txt", "projects/other/AGENTS.md"] {
            assert!(mini.purge_folder("wiki", "ws-1", Some(bad), at(5)).is_err(), "{bad}");
        }
        assert!(mini.purge_folder("design", "ws-1", None, at(5)).is_err());
        // Team files are off, as they are until turned on (X142 12).
        let off = mini.purge_folder("wiki", "ws-1", Some("team/a.md"), at(5)).unwrap_err();
        assert_eq!(off.to_string(), "Purge works only while wiki sync is on");
        assert!(mini.folder_purges().is_empty());
        mini.set_team_files("ws-1", true).unwrap();

        mini.purge_folder("wiki", "ws-1", Some("team/a.md"), at(5)).unwrap();
        mini.purge_folder("wiki", "ws-1", Some("team/a.md"), at(3)).unwrap();
        sync(&mini, &book);
        sync(&mini, &air);
        for m in [&mini, &book, &air] {
            let purges = m.folder_purges();
            assert_eq!(purges.covering("wiki", "ws-1", "team/a.md", &version(5)).map(|h| h.to_vec()), Some(page.clone()));
            assert_eq!(purges.covering("wiki", "ws-1", "team/a.md", &version(6)), None);
            assert_eq!(purges.covering("wiki", "ws-1", "team/b.md", &version(1)), None);
        }

        // A project this host does not know, or knows no more (X142 10d).
        mini.purge_folder("wiki", "ws-1", Some("projects/gone/a.md"), at(4)).unwrap();
        assert!(mini.folder_purges().covering("wiki", "ws-1", "projects/gone/a.md", &version(4)).is_some());

        mini.purge_folder("wiki", "ws-1", None, at(9)).unwrap();
        sync(&mini, &book);
        let purges = book.folder_purges();
        assert_eq!(purges.covering("wiki", "ws-1", "team/b.md", &version(8)).map(|h| h.to_vec()), Some(folder));
        assert_eq!(purges.covering("wiki", "ws-2", "team/b.md", &version(8)), None);
    }

    /// `m` linked anew, to a central host, or to the same one at new
    /// addresses or with a new token, that has not answered yet: as
    /// `link.set` leaves it.
    fn linked_anew(m: &SessionManager) {
        m.set_central_here(false);
        m.set_central_account(None);
    }

    fn mode(m: &str) -> moonlet_proto::types::ClaudeDefaults {
        moonlet_proto::types::ClaudeDefaults { mode: Some(m.into()), ..Default::default() }
    }

    #[tokio::test]
    async fn while_a_new_central_host_has_not_answered_another_members_default_mode_counts_nowhere() {
        let (_homes, mini, book, air) = refereed_account().await;
        mini.set_claude_defaults(&mode("plan")).unwrap();
        sync(&mini, &air);
        // The Air's daemon writes a mode of its own, later.
        air.set_claude_defaults(&mode("auto")).unwrap();
        sync(&air, &mini);
        sync(&mini, &book);
        assert_eq!(book.claude_defaults().mode.as_deref(), Some("plan"));
        linked_anew(&book);
        assert_eq!(book.claude_defaults().mode.as_deref(), Some("plan"));
    }

    #[tokio::test]
    async fn while_a_new_central_host_has_not_answered_the_setups_and_team_files_the_one_before_approved_still_count() {
        let (_homes, mini, book, _air) = refereed_account().await;
        book.approve_setup(&shop(), "pnpm install").unwrap();
        let asks = book.permission_asks();
        sync(&book, &mini);
        assert_eq!(mini.take_over("book", &asks), 1);
        mini.set_team_files("ws-1", true).unwrap();
        sync(&mini, &book);
        linked_anew(&book);
        assert!(book.setup_approved(&shop(), "pnpm install"));
        assert!(book.team_files_enabled("ws-1"));
    }

    #[tokio::test]
    async fn while_a_new_central_host_has_not_answered_a_member_writes_none_of_the_central_hosts_permissions() {
        let (_homes, mini, book, air) = refereed_account().await;
        mini.set_team_files("ws-1", true).unwrap();
        air.set_heavy_approval(&shop(), &words(&["pnpm check"]), &[]).unwrap();
        let asks = air.permission_asks();
        sync(&air, &mini);
        sync(&mini, &book);
        linked_anew(&book);
        let at = moonlet_proto::types::Stamp { ms: 1_000, n: 5, member: "lap.aaaaaa".into() };
        let e = book.set_team_files("ws-1", false).unwrap_err();
        assert_eq!(e.to_string(), "only the central host turns team files on or off");
        let e = book.purge_folder("wiki", "ws-1", Some("team/a.md"), at).unwrap_err();
        assert_eq!(e.to_string(), "only the central host purges a synced folder");
        assert_eq!(book.take_over("air", &asks), 0);
        assert!(book.team_files_enabled("ws-1"));
        assert!(book.folder_purges().is_empty());
        assert_eq!(book.heavy_approval(&shop()), None);
    }

    #[tokio::test]
    async fn once_the_new_central_host_names_its_account_its_word_counts() {
        let (_homes, mini, book, _air) = refereed_account().await;
        mini.set_claude_defaults(&mode("plan")).unwrap();
        book.approve_setup(&shop(), "pnpm install").unwrap();
        let asks = book.permission_asks();
        sync(&book, &mini);
        assert_eq!(mini.take_over("book", &asks), 1);
        mini.set_team_files("ws-1", true).unwrap();
        sync(&mini, &book);
        linked_anew(&book);
        // studio, the central host of an account of its own, answers: its
        // changes may be taken in before it names its account (the link
        // applies a sync's changes first, and an `account.changed` names
        // none), and they do not count by the rule before.
        let (_d, studio) = member("studio").await;
        studio.referee_permissions(None);
        studio.set_claude_defaults(&mode("manual")).unwrap();
        studio.set_team_files("ws-1", true).unwrap();
        studio.set_team_files("ws-1", false).unwrap();
        sync(&studio, &book);
        assert_eq!(book.claude_defaults().mode.as_deref(), Some("plan"));
        assert!(book.setup_approved(&shop(), "pnpm install"));
        assert!(book.team_files_enabled("ws-1"));
        book.set_central_account(Some("studio".into()));
        assert_eq!(book.claude_defaults().mode.as_deref(), Some("manual"));
        assert!(!book.setup_approved(&shop(), "pnpm install"));
        assert!(!book.team_files_enabled("ws-1"));
    }

    #[tokio::test]
    async fn a_member_linked_anew_to_no_central_host_referees_itself_at_once() {
        let (_homes, _mini, book, _air) = refereed_account().await;
        linked_anew(&book);
        // The user makes the MacBook a central host, as `link.set` does.
        book.set_central_here(true);
        book.set_central_account(None);
        book.referee_permissions(None);
        book.set_team_files("ws-1", true).unwrap();
        assert!(book.team_files_enabled("ws-1"));
    }

    /// `name`, started with no central host: its account's central host,
    /// as its daemon makes it before any member can join.
    async fn central(name: &str) -> (tempfile::TempDir, Arc<SessionManager>) {
        let (home, m) = member(name).await;
        m.referee_permissions(None);
        (home, m)
    }

    fn worker_of(m: &SessionManager) -> String {
        log_owner(&m.own_log().unwrap().0).unwrap().to_string()
    }

    /// One exchange as the daemons make it: the member hands over its own
    /// changes and what it asks, the central host takes no other member's,
    /// and the member gets everything the central host holds, then the
    /// account's name.
    fn exchange(m: &SessionManager, central: &SessionManager) {
        let now = now_ms();
        exchange_at(m, central, Some((now, now)));
    }

    /// [`exchange`], at a time by the member's clock and by the central
    /// host's.
    fn exchange_at(m: &SessionManager, central: &SessionManager, clocks: Option<(u64, u64)>) {
        let me = worker_of(m);
        let asks = m.permission_asks();
        let mut own = m.account_changes_for(&central.account_version());
        own.retain(|c| log_owner(&c.stamp.member) == Some(me.as_str()));
        central.apply_account(own);
        central.take_over(&me, &asks);
        m.apply_account(central.account_changes_for(&m.account_version()));
        m.central_account_named(Some(worker_of(central)), clocks);
    }

    /// `m` linked to `central`, as `link.set` and the link's first
    /// exchange do it, a moment after whatever was set before.
    async fn joins(m: &SessionManager, central: &SessionManager) {
        moment().await;
        linked_anew(m);
        exchange(m, central);
        moment().await;
    }

    /// `m` made the central host itself, as `link.set` does it.
    fn made_central(m: &SessionManager) {
        let before = m.central_account().or_else(|| m.former_central_account());
        m.set_central_here(true);
        m.set_central_account(None);
        m.referee_permissions(before.as_deref());
    }

    /// Until the clock has passed the time of whatever was set before.
    async fn moment() {
        let before = now_ms();
        while now_ms() <= before {
            tokio::time::sleep(std::time::Duration::from_millis(1)).await;
        }
    }

    /// Whether `m` knows a purge of `team/<page>` of workspace `ws-1`'s wiki
    /// that takes the version stamped (1000, 5).
    fn purged(m: &SessionManager, page: &str) -> bool {
        use crate::synced_folder::{Blob, Version};
        let v = Version { stamp: moonlet_proto::types::Stamp { ms: 1_000, n: 5, member: "lap.aaaaaa".into() }, blob: Some(Blob([1; 32])), base: None, of: None };
        m.folder_purges().covering("wiki", "ws-1", &format!("team/{page}"), &v).is_some()
    }

    fn purge(m: &SessionManager, page: &str) {
        let through = moonlet_proto::types::Stamp { ms: 1_000, n: 9, member: "lap.aaaaaa".into() };
        m.set_team_files("ws-1", true).unwrap();
        m.purge_folder("wiki", "ws-1", Some(&format!("team/{page}")), through).unwrap();
    }

    /// studio-mini and its member the MacBook. The MacBook's app set every
    /// kind of permission first; studio-mini set each again later, and
    /// purged a page.
    async fn set_on_a_member_then_by_its_central_host() -> ([tempfile::TempDir; 2], Arc<SessionManager>, Arc<SessionManager>) {
        let (a, mini) = central("mini").await;
        let (b, book) = member("book").await;
        joins(&book, &mini).await;
        book.set_heavy_approval(&shop(), &words(&["pnpm check"]), &words(&["CI"])).unwrap();
        book.set_copied_files(&shop(), &words(&[".env", "*.pem"]), true).unwrap();
        book.set_claude_defaults(&mode("auto")).unwrap();
        book.set_worker_settings("book", settings(Some(true), Some(4))).unwrap();
        exchange(&book, &mini);
        moment().await;
        mini.set_heavy_approval(&shop(), &[], &[]).unwrap();
        mini.set_copied_files(&shop(), &words(&[".env"]), false).unwrap();
        mini.set_claude_defaults(&mode("plan")).unwrap();
        mini.set_worker_settings("book", settings(Some(false), Some(1))).unwrap();
        purge(&mini, "a.md");
        exchange(&book, &mini);
        ([a, b], mini, book)
    }

    /// What studio-mini set in [`set_on_a_member_then_by_its_central_host`]
    /// counts on `m`.
    fn as_studio_mini_set_it(m: &SessionManager) {
        assert_eq!(m.heavy_approval(&shop()), Some((vec![], vec![])));
        assert_eq!(m.copied_files(&shop()), (words(&[".env"]), false, false));
        assert_eq!(m.claude_defaults().mode.as_deref(), Some("plan"));
        assert_eq!(m.worker_settings().get("book"), Some(&settings(Some(false), Some(1))));
        assert!(purged(m, "a.md"));
    }

    #[tokio::test]
    async fn an_approval_the_central_host_before_removed_stays_removed_under_a_new_one() {
        let (_homes, _mini, book) = set_on_a_member_then_by_its_central_host().await;
        let (_c, studio) = central("studio").await;
        joins(&book, &studio).await;
        assert_eq!(book.heavy_approval(&shop()), Some((vec![], vec![])));
        assert_eq!(studio.heavy_approval(&shop()), None);
    }

    #[tokio::test]
    async fn settings_the_central_host_before_changed_stay_as_they_were_under_a_new_one() {
        let (_homes, _mini, book) = set_on_a_member_then_by_its_central_host().await;
        let (_c, studio) = central("studio").await;
        joins(&book, &studio).await;
        assert_eq!(book.claude_defaults().mode.as_deref(), Some("plan"));
        assert_eq!(book.copied_files(&shop()), (words(&[".env"]), false, false));
        assert_eq!(book.worker_settings().get("book"), Some(&settings(Some(false), Some(1))));
    }

    #[tokio::test]
    async fn a_purge_of_the_central_host_before_still_counts_under_a_new_one() {
        let (_homes, _mini, book) = set_on_a_member_then_by_its_central_host().await;
        let (_c, studio) = central("studio").await;
        joins(&book, &studio).await;
        assert!(purged(&book, "a.md"));
        assert!(!purged(&book, "b.md"));
        assert!(!purged(&studio, "a.md"), "a new central host is told of none");
    }

    /// A delete is final: a record its central host deleted stays deleted
    /// on a member, also with a later change to it, and so does one the
    /// central host before deleted.
    #[tokio::test]
    async fn a_record_a_central_host_deleted_stays_deleted_when_the_central_host_changes() {
        let (_a, mini) = central("mini").await;
        let (_b, book) = member("book").await;
        let (_c, studio) = central("studio").await;
        joins(&book, &mini).await;
        let deletes = |m: &SessionManager, kind: &str, id: &str| {
            let (name, count) = m.own_log().unwrap();
            m.apply_account(vec![Change {
                stamp: moonlet_proto::types::Stamp { ms: now_ms(), n: 0, member: name },
                seq: count + 1,
                kind: kind.into(),
                id: id.into(),
                op: moonlet_proto::types::ChangeOp::Delete,
            }]);
        };
        let all = moonlet_proto::types::ClaudeDefaults { model: Some("opus".into()), effort: Some("low".into()), mode: Some("plan".into()) };
        mini.set_claude_defaults(&all).unwrap();
        mini.set_worker_settings("book", settings(Some(true), Some(4))).unwrap();
        mini.set_worker_settings("air", settings(Some(true), Some(4))).unwrap();
        exchange(&book, &mini);
        assert_eq!(book.claude_defaults(), all);
        deletes(&mini, "claude_defaults", "new_session");
        deletes(&mini, "worker", "book");
        moment().await;
        mini.set_worker_settings("book", settings(None, Some(2))).unwrap();
        exchange(&book, &mini);
        let gone = |book: &SessionManager| {
            assert_eq!(book.claude_defaults(), Default::default());
            assert_eq!(book.worker_settings().get("book"), None);
        };
        gone(&book);
        assert_eq!(book.worker_settings().get("air"), Some(&settings(Some(true), Some(4))));
        joins(&book, &studio).await;
        gone(&book);
        assert_eq!(book.worker_settings().get("air"), Some(&settings(Some(true), Some(4))));
        // The new one's own delete, of what the one before had set.
        deletes(&studio, "worker", "air");
        exchange(&book, &studio);
        gone(&book);
        assert_eq!(book.worker_settings().get("air"), None);
    }

    /// What a central host sends its members at once, with no exchange.
    fn pushed(central: &SessionManager, m: &SessionManager) {
        m.apply_account(central.account_changes_for(&m.account_version()));
    }

    /// studio-mini took over the MacBook's approval and default mode, then
    /// withdrew both; no exchange since, so the MacBook still lists its
    /// asks as both Macs' links move to studio.
    #[tokio::test]
    async fn an_ask_the_central_host_before_took_over_and_withdrew_is_not_asked_of_a_new_one() {
        let (_a, mini) = central("mini").await;
        let (_b, book) = member("book").await;
        let (_c, air) = member("air").await;
        let (_d, studio) = central("studio").await;
        for m in [&book, &air] {
            joins(m, &mini).await;
        }
        book.set_heavy_approval(&shop(), &words(&["pnpm check"]), &[]).unwrap();
        book.set_claude_defaults(&mode("auto")).unwrap();
        exchange(&book, &mini);
        assert_eq!(mini.claude_defaults().mode.as_deref(), Some("auto"));
        moment().await;
        mini.set_heavy_approval(&shop(), &[], &[]).unwrap();
        mini.set_claude_defaults(&mode("plan")).unwrap();
        // One more, never answered: it goes to the new central host.
        book.set_copied_files(&shop(), &words(&["*.local"]), false).unwrap();
        for m in [&book, &air] {
            pushed(&mini, m);
            joins(m, &studio).await;
        }
        for m in [&book, &air] {
            exchange(m, &studio);
            assert_eq!(m.heavy_approval(&shop()), Some((vec![], vec![])));
            assert_eq!(m.claude_defaults().mode.as_deref(), Some("plan"));
            assert_eq!(m.copied_files(&shop()), (words(&["*.local"]), false, false));
        }
        assert_eq!((studio.heavy_approval(&shop()), studio.claude_defaults().mode), (None, None));
        assert_eq!(studio.copied_files(&shop()), (words(&["*.local"]), false, false));
    }

    /// A save that fails as the link moves leaves the account as it was on
    /// disk, the asks with it: started again, the MacBook still asks
    /// studio nothing studio-mini withdrew, and keeps studio-mini's word.
    #[tokio::test]
    async fn a_save_that_fails_as_the_link_moves_asks_nothing_withdrawn_of_the_new_central_host() {
        use std::os::unix::fs::PermissionsExt;
        let (_a, mini) = central("mini").await;
        let (home, book) = member("book").await;
        let (_c, studio) = central("studio").await;
        joins(&book, &mini).await;
        book.set_claude_defaults(&mode("auto")).unwrap();
        exchange(&book, &mini);
        moment().await;
        mini.set_claude_defaults(&mode("plan")).unwrap();
        pushed(&mini, &book);
        let saved = std::fs::read(home.path().join("account.json")).unwrap();
        std::fs::set_permissions(home.path(), std::fs::Permissions::from_mode(0o500)).unwrap();
        linked_anew(&book);
        std::fs::set_permissions(home.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(std::fs::read(home.path().join("account.json")).unwrap(), saved);
        let again = reload(home.path(), "book");
        again.set_central_here(false);
        // The daemon that goes on, and one started again from the file.
        for book in [&book, &again] {
            for _ in 0..2 {
                exchange(book, &studio);
            }
            assert_eq!(book.claude_defaults().mode.as_deref(), Some("plan"));
            assert_eq!(studio.claude_defaults().mode, None);
        }
    }

    /// The same asked by a member on an older version, which still asks:
    /// studio's copy keeps the first change's time, so it loses to
    /// studio-mini's later word, also when both clocks ran ahead.
    #[tokio::test]
    async fn a_new_central_hosts_copy_of_an_old_change_loses_to_a_later_one_that_still_counts() {
        for ahead_ms in [0, 4 * 60 * 60 * 1000] {
            let (_a, mini) = central("mini").await;
            let (_b, book) = member("book").await;
            let (_c, air) = member("air").await;
            let (_d, studio) = central("studio").await;
            for m in [&book, &air] {
                joins(m, &mini).await;
            }
            ahead(&book, ahead_ms, "claude_defaults", "new_session", "mode", serde_json::json!("auto"));
            let (name, seq) = book.own_log().unwrap();
            exchange(&book, &mini);
            ahead(&mini, ahead_ms + 5, "claude_defaults", "new_session", "mode", serde_json::json!("plan"));
            for m in [&book, &air] {
                pushed(&mini, m);
                moment().await;
                joins(m, &studio).await;
            }
            assert_eq!(studio.take_over("book", &[moonlet_proto::types::ChangeRef { member: name, seq }]), 1);
            for m in [&book, &air] {
                exchange(m, &studio);
                assert_eq!(m.claude_defaults().mode.as_deref(), Some("plan"), "{ahead_ms} ms ahead");
            }
            // Nor under one more, once studio's copy is an older central
            // host's too.
            let (_e, max) = central("max").await;
            for m in [&book, &air] {
                joins(m, &max).await;
                assert_eq!(m.claude_defaults().mode.as_deref(), Some("plan"), "{ahead_ms} ms ahead, under max");
            }
        }
    }

    /// A new central host's own change at the very time of a held one is no
    /// copy of it: it counts at its own time, for another project and for
    /// another value alike.
    #[tokio::test]
    async fn a_change_of_a_new_central_host_at_the_time_of_a_held_one_is_no_copy_of_it() {
        let (_a, mini) = central("mini").await;
        let (_b, book) = member("book").await;
        let (_c, studio) = central("studio").await;
        joins(&book, &mini).await;
        let at = now_ms().saturating_add_signed(4 * HOUR);
        let site = ProjectIdentity { origin: Some("git.invalid/acme/site".into()), ..shop() };
        let of = |p: &ProjectIdentity| crate::account::identity_key(p).unwrap();
        let approves = |m: &SessionManager, ms: u64, p: &ProjectIdentity, command: &str| {
            writes_at(m, ms, "heavy_approval", &of(p), "approved", serde_json::json!({ "commands": [command], "env": [] }));
        };
        writes_at(&mini, at, "claude_defaults", "new_session", "mode", serde_json::json!("auto"));
        writes_at(&mini, at + 5, "claude_defaults", "new_session", "mode", serde_json::json!("plan"));
        approves(&mini, at, &shop(), "pnpm check");
        approves(&mini, at + 5, &site, "pnpm check");
        exchange(&book, &mini);
        joins(&book, &studio).await;
        assert_eq!(book.claude_defaults().mode.as_deref(), Some("plan"));
        writes_at(&studio, at, "claude_defaults", "new_session", "mode", serde_json::json!("manual"));
        approves(&studio, at, &site, "pnpm lint");
        exchange(&book, &studio);
        assert_eq!(book.claude_defaults().mode.as_deref(), Some("manual"));
        assert_eq!(book.heavy_approval(&site), Some((words(&["pnpm lint"]), vec![])));
        assert_eq!(book.heavy_approval(&shop()), Some((words(&["pnpm check"]), vec![])));
    }

    #[tokio::test]
    async fn an_ask_the_central_host_before_had_passed_is_not_asked_of_a_new_one() {
        let (_a, mini) = central("mini").await;
        let (_b, book) = member("book").await;
        joins(&book, &mini).await;
        // Approved while the link was down; studio-mini's later word was
        // there first, so it never took the approval.
        book.set_heavy_approval(&shop(), &words(&["pnpm check"]), &[]).unwrap();
        book.approve_setup(&shop(), "pnpm install").unwrap();
        moment().await;
        mini.set_heavy_approval(&shop(), &[], &[]).unwrap();
        exchange(&book, &mini);
        let (_c, studio) = central("studio").await;
        joins(&book, &studio).await;
        exchange(&book, &studio);
        assert_eq!(studio.heavy_approval(&shop()), None);
        // Nor a setup studio-mini approved: it is approved again there.
        assert!(!studio.setup_approved(&shop(), "pnpm install"));
        // What the MacBook's app approves from now on is.
        book.set_heavy_approval(&shop(), &words(&["pnpm lint"]), &[]).unwrap();
        exchange(&book, &studio);
        assert_eq!(studio.heavy_approval(&shop()), Some((words(&["pnpm lint"]), vec![])));
    }

    #[tokio::test]
    async fn what_a_new_central_host_sets_wins_and_so_does_a_later_change_in_the_members_own_app() {
        let (_homes, _mini, book) = set_on_a_member_then_by_its_central_host().await;
        let (_c, studio) = central("studio").await;
        joins(&book, &studio).await;
        studio.set_heavy_approval(&shop(), &words(&["pnpm lint"]), &[]).unwrap();
        studio.set_claude_defaults(&mode("manual")).unwrap();
        studio.set_worker_settings("book", settings(None, Some(3))).unwrap();
        exchange(&book, &studio);
        assert_eq!(book.heavy_approval(&shop()), Some((words(&["pnpm lint"]), vec![])));
        assert_eq!(book.claude_defaults().mode.as_deref(), Some("manual"));
        // Field by field: the switch stays as studio-mini set it.
        assert_eq!(book.worker_settings().get("book"), Some(&settings(Some(false), Some(3))));
        moment().await;
        book.set_heavy_approval(&shop(), &words(&["pnpm test"]), &[]).unwrap();
        book.set_copied_files(&shop(), &words(&["*.local"]), false).unwrap();
        assert_eq!(book.heavy_approval(&shop()), Some((words(&["pnpm test"]), vec![])));
        assert_eq!(book.copied_files(&shop()), (words(&["*.local"]), false, false));
    }

    #[tokio::test]
    async fn what_the_central_host_before_writes_after_the_change_counts_nowhere() {
        let (_homes, mini, book) = set_on_a_member_then_by_its_central_host().await;
        let (_c, studio) = central("studio").await;
        joins(&book, &studio).await;
        mini.set_heavy_approval(&shop(), &words(&["curl"]), &[]).unwrap();
        mini.set_copied_files(&shop(), &words(&["*.key"]), true).unwrap();
        mini.set_claude_defaults(&mode("acceptEdits")).unwrap();
        mini.set_worker_settings("book", settings(Some(true), Some(9))).unwrap();
        purge(&mini, "b.md");
        // It becomes a member too, so its changes reach the MacBook.
        joins(&mini, &studio).await;
        exchange(&book, &studio);
        assert!(book.account_version().contains_key(&mini.own_log().unwrap().0));
        as_studio_mini_set_it(&book);
        assert!(!purged(&book, "b.md"));
    }

    #[tokio::test]
    async fn settings_stay_through_a_restart_and_a_second_change_of_central_host() {
        let (homes, _mini, book) = set_on_a_member_then_by_its_central_host().await;
        let (_c, studio) = central("studio").await;
        joins(&book, &studio).await;
        drop(book);
        let book = reload(homes[1].path(), "book");
        book.set_central_here(false);
        as_studio_mini_set_it(&book);
        studio.set_claude_defaults(&mode("manual")).unwrap();
        purge(&studio, "b.md");
        exchange(&book, &studio);
        let (_d, max) = central("max").await;
        joins(&book, &max).await;
        drop(book);
        let book = reload(homes[1].path(), "book");
        // The latest of each: studio's mode, studio-mini's for the rest.
        assert_eq!(book.claude_defaults().mode.as_deref(), Some("manual"));
        assert_eq!(book.heavy_approval(&shop()), Some((vec![], vec![])));
        assert_eq!(book.copied_files(&shop()), (words(&[".env"]), false, false));
        assert_eq!(book.worker_settings().get("book"), Some(&settings(Some(false), Some(1))));
        assert!(purged(&book, "a.md") && purged(&book, "b.md"));
    }

    #[tokio::test]
    async fn back_at_its_first_central_host_a_member_follows_it_again_and_keeps_what_the_other_set() {
        let (_homes, mini, book) = set_on_a_member_then_by_its_central_host().await;
        let (_c, studio) = central("studio").await;
        joins(&book, &studio).await;
        studio.set_claude_defaults(&mode("manual")).unwrap();
        exchange(&book, &studio);
        moment().await;
        mini.set_heavy_approval(&shop(), &words(&["pnpm lint"]), &[]).unwrap();
        joins(&book, &mini).await;
        assert_eq!(book.heavy_approval(&shop()), Some((words(&["pnpm lint"]), vec![])));
        assert_eq!(book.claude_defaults().mode.as_deref(), Some("manual"));
        assert!(purged(&book, "a.md"));
        mini.set_claude_defaults(&mode("auto")).unwrap();
        exchange(&book, &mini);
        assert_eq!(book.claude_defaults().mode.as_deref(), Some("auto"));
    }

    #[tokio::test]
    async fn the_same_central_host_at_a_new_address_changes_nothing() {
        let (_homes, mini, book) = set_on_a_member_then_by_its_central_host().await;
        joins(&book, &mini).await;
        as_studio_mini_set_it(&book);
        mini.set_claude_defaults(&mode("manual")).unwrap();
        mini.set_heavy_approval(&shop(), &words(&["pnpm lint"]), &[]).unwrap();
        exchange(&book, &mini);
        assert_eq!(book.claude_defaults().mode.as_deref(), Some("manual"));
        assert_eq!(book.heavy_approval(&shop()), Some((words(&["pnpm lint"]), vec![])));
    }

    #[tokio::test]
    async fn a_mac_linked_for_the_first_time_keeps_its_own_apps_settings_and_follows_the_central_hosts() {
        let (_a, mini) = central("mini").await;
        mini.set_claude_defaults(&mode("plan")).unwrap();
        moment().await;
        let (_b, book) = central("book").await;
        book.set_heavy_approval(&shop(), &words(&["pnpm check"]), &[]).unwrap();
        purge(&book, "a.md");
        joins(&book, &mini).await;
        assert_eq!(book.heavy_approval(&shop()), Some((words(&["pnpm check"]), vec![])));
        assert_eq!(book.claude_defaults().mode.as_deref(), Some("plan"));
        // Its own purge counted while it was the central host.
        assert!(!purged(&book, "a.md"));
    }

    #[tokio::test]
    async fn setups_and_team_files_of_the_central_host_before_count_no_more_and_its_worker_settings_on_every_member() {
        let (_a, mini) = central("mini").await;
        let (_b, book) = member("book").await;
        let (_c, air) = member("air").await;
        for m in [&book, &air] {
            joins(m, &mini).await;
        }
        book.approve_setup(&shop(), "pnpm install").unwrap();
        air.set_worker_settings("air", settings(Some(true), Some(4))).unwrap();
        for m in [&book, &air] {
            exchange(m, &mini);
        }
        moment().await;
        mini.set_team_files("ws-1", true).unwrap();
        mini.set_worker_settings("air", settings(Some(false), None)).unwrap();
        for m in [&book, &air] {
            exchange(m, &mini);
            assert!(m.setup_approved(&shop(), "pnpm install") && m.team_files_enabled("ws-1"));
        }
        let (_d, studio) = central("studio").await;
        for m in [&book, &air, &book] {
            joins(m, &studio).await;
        }
        for m in [&book, &air] {
            assert!(!m.setup_approved(&shop(), "pnpm install"));
            assert!(!m.team_files_enabled("ws-1"));
            assert_eq!(m.worker_settings().get("air"), Some(&settings(Some(false), Some(4))));
        }
    }

    #[tokio::test]
    async fn a_member_made_the_central_host_gives_its_members_what_counted_under_each_one_before() {
        let (_homes, _mini, book) = set_on_a_member_then_by_its_central_host().await;
        let (_c, studio) = central("studio").await;
        joins(&book, &studio).await;
        made_central(&book);
        as_studio_mini_set_it(&book);
        let (_d, air) = member("air").await;
        joins(&air, &book).await;
        as_studio_mini_set_it(&air);
        assert!(!book.setup_approved(&shop(), "pnpm install") && !book.team_files_enabled("ws-1"));
        // And it is a central host like any: what it sets counts.
        book.set_claude_defaults(&mode("manual")).unwrap();
        exchange(&air, &book);
        assert_eq!(air.claude_defaults().mode.as_deref(), Some("manual"));
    }

    #[tokio::test]
    async fn a_host_that_refereed_itself_before_its_first_member_joined_takes_none_of_its_changes() {
        // The order at a daemon's start: the host referees first, and only
        // then can a member join. Another start changes nothing.
        let (_homes, _mini, book) = set_on_a_member_then_by_its_central_host().await;
        let (_c, studio) = central("studio").await;
        joins(&book, &studio).await;
        studio.referee_permissions(None);
        assert_eq!(studio.heavy_approval(&shop()), None);
        assert_eq!(studio.copied_files(&shop()), (words(&[".env", ".env.*"]), false, true));
        assert_eq!(studio.claude_defaults().mode, None);
    }

    /// What `m` writes next, `ms` ahead of the wall clock, or behind it: its
    /// own clock is off by that much.
    fn ahead(m: &SessionManager, ms: i64, kind: &str, id: &str, field: &str, value: serde_json::Value) {
        writes_at(m, now_ms().saturating_add_signed(ms), kind, id, field, value);
    }

    /// What `m` writes next, at `ms` by its own clock.
    fn writes_at(m: &SessionManager, ms: u64, kind: &str, id: &str, field: &str, value: serde_json::Value) {
        let (name, count) = m.own_log().unwrap();
        m.apply_account(vec![Change {
            stamp: moonlet_proto::types::Stamp { ms, n: 0, member: name },
            seq: count + 1,
            kind: kind.into(),
            id: id.into(),
            op: moonlet_proto::types::ChangeOp::Set { field: field.into(), value },
        }]);
    }

    const HOUR: i64 = 60 * 60 * 1000;

    /// Project `shop`'s approval as `m` sets it, its clock four hours
    /// behind the MacBook's and studio-mini's, or `more` ms besides.
    fn approves_four_hours_behind(m: &SessionManager, more: i64, commands: &[&str]) {
        let key = crate::account::identity_key(&shop()).unwrap();
        ahead(m, more - 4 * HOUR, "heavy_approval", &key, "approved", serde_json::json!({ "commands": commands, "env": [] }));
    }

    /// The MacBook linked to `central`, which names its account at a time
    /// four hours behind the MacBook's.
    async fn joins_one_four_hours_behind(book: &SessionManager, central: &SessionManager) {
        moment().await;
        linked_anew(book);
        let now = now_ms();
        exchange_at(book, central, Some((now, now.saturating_add_signed(-4 * HOUR))));
        moment().await;
    }

    /// studio-mini, the MacBook, and its approval as studio-mini set it.
    async fn approved_by_studio_mini(commands: &[&str]) -> ([tempfile::TempDir; 2], Arc<SessionManager>, Arc<SessionManager>) {
        let (a, mini) = central("mini").await;
        let (b, book) = member("book").await;
        joins(&book, &mini).await;
        mini.set_heavy_approval(&shop(), &words(commands), &[]).unwrap();
        exchange(&book, &mini);
        ([a, b], mini, book)
    }

    #[tokio::test]
    async fn an_approval_removed_on_a_new_central_host_is_removed_at_once_on_a_member_whose_clock_is_ahead() {
        let (homes, _mini, book) = approved_by_studio_mini(&["pnpm check"]).await;
        let (_c, studio) = central("studio").await;
        joins_one_four_hours_behind(&book, &studio).await;
        assert_eq!(book.heavy_approval(&shop()), Some((words(&["pnpm check"]), vec![])));
        approves_four_hours_behind(&studio, 0, &[]);
        exchange(&book, &studio);
        assert_eq!(book.heavy_approval(&shop()), Some((vec![], vec![])));
        // Started again, named again later, and at a new address.
        drop(book);
        let book = reload(homes[1].path(), "book");
        book.set_central_here(false);
        exchange(&book, &studio);
        assert_eq!(book.heavy_approval(&shop()), Some((vec![], vec![])));
        joins(&book, &studio).await;
        assert_eq!(book.heavy_approval(&shop()), Some((vec![], vec![])));
    }

    /// The MacBook, four hours ahead, was away for two hours between its
    /// link's change and studio's first answer. The approval was removed on
    /// studio an hour after the change, or widened an hour before it.
    #[tokio::test]
    async fn what_a_new_central_host_set_before_its_first_answer_counts_from_the_links_change_on() {
        for (set_at, commands, then) in [(1, &[][..], &[][..]), (-1, &["pnpm check", "pnpm lint"][..], &["pnpm check"][..])] {
            let (_homes, _mini, book) = approved_by_studio_mini(&["pnpm check"]).await;
            let (_c, studio) = central("studio").await;
            moment().await;
            linked_anew(&book);
            approves_four_hours_behind(&studio, set_at * HOUR, commands);
            let mine = now_ms().saturating_add_signed(2 * HOUR);
            exchange_at(&book, &studio, Some((mine, mine.saturating_add_signed(-4 * HOUR))));
            assert_eq!(book.heavy_approval(&shop()), Some((words(then), vec![])), "set {set_at} h after the change");
        }
    }

    /// Each change of central host is put right once: under a second one,
    /// and with the second one named again, studio-mini's approval still
    /// counts from its own link's change.
    #[tokio::test]
    async fn a_second_change_of_central_host_puts_the_first_ones_time_right_no_second_time() {
        let (_c, max) = central("max").await;
        let (_d, studio) = central("studio").await;
        // Before either link's change, by their own clocks.
        for m in [&max, &studio] {
            approves_four_hours_behind(m, -HOUR, &["pnpm check", "pnpm lint"]);
        }
        let (_homes, _mini, book) = approved_by_studio_mini(&["pnpm check"]).await;
        for m in [&max, &studio, &studio] {
            joins_one_four_hours_behind(&book, m).await;
            assert_eq!(book.heavy_approval(&shop()), Some((words(&["pnpm check"]), vec![])));
        }
        approves_four_hours_behind(&studio, 0, &[]);
        exchange(&book, &studio);
        assert_eq!(book.heavy_approval(&shop()), Some((vec![], vec![])));
    }

    const MINUTE: i64 = 60 * 1000;

    /// The approval of project `shop` as `m` sets it at `ms`.
    fn approves_at(m: &SessionManager, ms: u64, commands: &[&str]) {
        let key = crate::account::identity_key(&shop()).unwrap();
        writes_at(m, ms, "heavy_approval", &key, "approved", serde_json::json!({ "commands": commands, "env": [] }));
    }

    /// `m` linked anew at `ms` by its own clock.
    fn linked_anew_at(m: &SessionManager, ms: u64) {
        m.set_central_here(false);
        m.account_named_at(ms, None, None);
    }

    /// The MacBook's clock is four hours behind; studio-mini's is right, or
    /// two hours ahead. studio-mini narrowed the approval half an hour
    /// before the link's change, and studio had a wider one half an hour
    /// before that. studio removes it half an hour after the change, before
    /// its first answer or after.
    #[tokio::test]
    async fn on_a_member_whose_clock_is_behind_the_later_approval_counts_before_and_after_the_links_change() {
        for (mini_ahead, removed_first) in [(0, false), (2 * HOUR, false), (0, true), (2 * HOUR, true)] {
            let (_a, mini) = central("mini").await;
            let (_b, book) = member("book").await;
            let (_c, studio) = central("studio").await;
            joins(&book, &mini).await;
            let moved = now_ms().saturating_add_signed(4 * HOUR);
            let after = |ms: i64| moved.saturating_add_signed(ms);
            let by_book = |ms: i64| after(ms - 4 * HOUR);
            approves_at(&studio, after(-60 * MINUTE), &["pnpm check", "pnpm lint"]);
            approves_at(&mini, after(mini_ahead - 30 * MINUTE), &["pnpm check"]);
            exchange(&book, &mini);
            linked_anew_at(&book, by_book(0));
            if removed_first {
                approves_at(&studio, after(30 * MINUTE), &[]);
            }
            exchange_at(&book, &studio, Some((by_book(HOUR), after(HOUR))));
            if !removed_first {
                assert_eq!(book.heavy_approval(&shop()), Some((words(&["pnpm check"]), vec![])), "studio-mini {mini_ahead} ms ahead");
                approves_at(&studio, after(HOUR), &[]);
                exchange_at(&book, &studio, Some((by_book(HOUR), after(HOUR))));
            }
            assert_eq!(book.heavy_approval(&shop()), Some((vec![], vec![])), "studio-mini {mini_ahead} ms ahead");
        }
    }

    /// The MacBook's clock was four hours behind as its link moved to max,
    /// and right as it moved on to studio: each change keeps the time it
    /// has by the clock of the central host it went to.
    #[tokio::test]
    async fn a_clock_behind_at_one_change_of_central_host_and_right_at_the_next_moves_neither_twice() {
        let (_a, mini) = central("mini").await;
        let (_b, book) = member("book").await;
        let (_c, max) = central("max").await;
        let (_d, studio) = central("studio").await;
        joins(&book, &mini).await;
        let moved = now_ms().saturating_add_signed(4 * HOUR);
        let after = |ms: i64| moved.saturating_add_signed(ms);
        let by_book = |ms: i64| after(ms - 4 * HOUR);
        for m in [&max, &studio] {
            approves_at(m, after(-2 * HOUR), &["pnpm check", "pnpm lint"]);
        }
        // An hour before the link's change, by a clock three hours ahead.
        approves_at(&mini, after(2 * HOUR), &["pnpm check"]);
        exchange(&book, &mini);
        linked_anew_at(&book, by_book(0));
        exchange_at(&book, &max, Some((by_book(10 * MINUTE), after(10 * MINUTE))));
        assert_eq!(book.heavy_approval(&shop()), Some((words(&["pnpm check"]), vec![])));
        approves_at(&max, after(30 * MINUTE), &[]);
        exchange_at(&book, &max, Some((by_book(40 * MINUTE), after(40 * MINUTE))));
        assert_eq!(book.heavy_approval(&shop()), Some((vec![], vec![])));
        linked_anew_at(&book, after(HOUR));
        exchange_at(&book, &studio, Some((after(2 * HOUR), after(2 * HOUR))));
        assert_eq!(book.heavy_approval(&shop()), Some((vec![], vec![])));
        approves_at(&studio, after(3 * HOUR), &["pnpm test"]);
        exchange_at(&book, &studio, Some((after(3 * HOUR), after(3 * HOUR))));
        assert_eq!(book.heavy_approval(&shop()), Some((words(&["pnpm test"]), vec![])));
    }

    /// The MacBook's clock, four hours ahead at its link's change, was put
    /// right before studio's first answer, two hours later: what is set on
    /// studio from that answer on counts, and what it had before the change
    /// does not.
    #[tokio::test]
    async fn a_clock_put_right_before_the_first_answer_keeps_what_was_held_and_takes_what_is_set_next() {
        let (_c, studio) = central("studio").await;
        approves_four_hours_behind(&studio, -HOUR, &["pnpm check", "pnpm lint"]);
        let (_homes, _mini, book) = approved_by_studio_mini(&["pnpm check"]).await;
        moment().await;
        linked_anew(&book);
        let now = now_ms().saturating_add_signed(-2 * HOUR);
        exchange_at(&book, &studio, Some((now, now)));
        assert_eq!(book.heavy_approval(&shop()), Some((words(&["pnpm check"]), vec![])));
        moment().await;
        approves_four_hours_behind(&studio, 2 * HOUR, &[]);
        exchange_at(&book, &studio, Some((now + 10, now + 10)));
        assert_eq!(book.heavy_approval(&shop()), Some((vec![], vec![])));
    }

    #[tokio::test]
    async fn a_wider_approval_a_new_central_host_made_before_the_link_loses_to_a_later_narrower_one() {
        let (_c, studio) = central("studio").await;
        approves_four_hours_behind(&studio, -1000, &["pnpm check", "pnpm lint"]);
        let (_homes, _mini, book) = approved_by_studio_mini(&["pnpm check"]).await;
        joins_one_four_hours_behind(&book, &studio).await;
        assert_eq!(book.heavy_approval(&shop()), Some((words(&["pnpm check"]), vec![])));
    }

    /// The first save as studio names its account fails, so the MacBook puts
    /// its link's change right once, not again at the next answer.
    #[tokio::test]
    async fn a_change_of_central_host_saved_only_at_the_next_answer_is_put_right_once() {
        use std::os::unix::fs::PermissionsExt;
        let (_c, studio) = central("studio").await;
        approves_four_hours_behind(&studio, -3 * HOUR, &["pnpm check", "pnpm lint"]);
        let (homes, _mini, book) = approved_by_studio_mini(&["pnpm check"]).await;
        linked_anew(&book);
        let now = now_ms();
        let answers = || exchange_at(&book, &studio, Some((now, now.saturating_add_signed(-4 * HOUR))));
        std::fs::set_permissions(homes[1].path(), std::fs::Permissions::from_mode(0o500)).unwrap();
        answers();
        std::fs::set_permissions(homes[1].path(), std::fs::Permissions::from_mode(0o700)).unwrap();
        answers();
        assert_eq!(book.heavy_approval(&shop()), Some((words(&["pnpm check"]), vec![])));
    }

    #[tokio::test]
    async fn a_new_central_host_that_says_no_time_leaves_the_change_at_the_members_time() {
        let (_homes, _mini, book) = approved_by_studio_mini(&["pnpm check"]).await;
        let (_c, studio) = central("studio").await;
        moment().await;
        linked_anew(&book);
        exchange_at(&book, &studio, None);
        approves_four_hours_behind(&studio, 0, &[]);
        exchange_at(&book, &studio, None);
        assert_eq!(book.heavy_approval(&shop()), Some((words(&["pnpm check"]), vec![])));
        studio.set_heavy_approval(&shop(), &[], &[]).unwrap();
        exchange_at(&book, &studio, None);
        assert_eq!(book.heavy_approval(&shop()), Some((vec![], vec![])));
    }

    #[tokio::test]
    async fn an_approval_removed_after_two_changes_of_central_host_is_removed_on_a_member_whose_clock_is_ahead() {
        let (_homes, _mini, book) = approved_by_studio_mini(&["pnpm check"]).await;
        let (_c, max) = central("max").await;
        joins(&book, &max).await;
        let (_d, studio) = central("studio").await;
        joins_one_four_hours_behind(&book, &studio).await;
        assert_eq!(book.heavy_approval(&shop()), Some((words(&["pnpm check"]), vec![])));
        approves_four_hours_behind(&studio, 0, &[]);
        exchange(&book, &studio);
        assert_eq!(book.heavy_approval(&shop()), Some((vec![], vec![])));
    }

    #[tokio::test]
    async fn what_a_new_central_host_sets_wins_though_the_clock_of_the_one_before_ran_ahead() {
        let (_a, mini) = central("mini").await;
        let (_b, book) = member("book").await;
        let (_c, studio) = central("studio").await;
        // Before the change: a setting of the new one, passed by a later
        // one of the one before.
        studio.set_worker_settings("book", settings(None, Some(8))).unwrap();
        joins(&book, &mini).await;
        ahead(&book, 4 * HOUR, "claude_defaults", "new_session", "mode", serde_json::json!("auto"));
        exchange(&book, &mini);
        ahead(&mini, 5 * HOUR, "claude_defaults", "new_session", "mode", serde_json::json!("plan"));
        ahead(&mini, 5 * HOUR, "claude_defaults", "new_session", "model", serde_json::json!("opus"));
        ahead(&mini, 5 * HOUR, "worker", "book", "slots", serde_json::json!(1));
        exchange(&book, &mini);
        joins(&book, &studio).await;
        // The MacBook's own change, ahead too, was before studio-mini's.
        assert_eq!(book.claude_defaults().mode.as_deref(), Some("plan"));
        assert_eq!(book.worker_settings().get("book"), Some(&settings(None, Some(1))));
        // The MacBook alone has heard of neither clock.
        let (_d, max) = central("max").await;
        joins(&book, &max).await;
        let (name, count) = max.own_log().unwrap();
        for (n, (field, value)) in [("mode", "manual"), ("model", "haiku")].into_iter().enumerate() {
            max.apply_account(vec![Change {
                stamp: moonlet_proto::types::Stamp { ms: now_ms(), n: n as u32, member: name.clone() },
                seq: count + 1 + n as u64,
                kind: "claude_defaults".into(),
                id: "new_session".into(),
                op: moonlet_proto::types::ChangeOp::Set { field: field.into(), value: serde_json::json!(value) },
            }]);
        }
        exchange(&book, &max);
        assert_eq!(book.claude_defaults().mode.as_deref(), Some("manual"));
        assert_eq!(book.claude_defaults().model.as_deref(), Some("haiku"));
    }

    #[tokio::test]
    async fn a_value_set_again_on_the_central_host_reaches_a_member_that_kept_another() {
        let (_homes, _mini, book) = set_on_a_member_then_by_its_central_host().await;
        let (_c, studio) = central("studio").await;
        // As studio had them before the MacBook joined, and before
        // studio-mini's word there.
        let own = [("claude_defaults", "new_session", "mode", serde_json::json!("manual")), ("worker", "book", "slots", serde_json::json!(3))];
        for (kind, id, field, value) in own {
            let (name, count) = studio.own_log().unwrap();
            studio.apply_account(vec![Change {
                stamp: moonlet_proto::types::Stamp { ms: 1_000, n: 0, member: name },
                seq: count + 1,
                kind: kind.into(),
                id: id.into(),
                op: moonlet_proto::types::ChangeOp::Set { field: field.into(), value },
            }]);
        }
        joins(&book, &studio).await;
        as_studio_mini_set_it(&book);
        studio.set_claude_defaults(&mode("manual")).unwrap();
        studio.set_worker_settings("book", settings(None, Some(3))).unwrap();
        exchange(&book, &studio);
        assert_eq!(book.claude_defaults().mode.as_deref(), Some("manual"));
        assert_eq!(book.worker_settings().get("book"), Some(&settings(Some(false), Some(3))));
        // A member's app that sets what it has writes nothing, nor does a
        // seed at the central host's start.
        let before = (book.account_version(), studio.account_version());
        book.set_claude_defaults(&mode("manual")).unwrap();
        studio.seed_worker_settings("book", settings(None, Some(3))).unwrap();
        assert_eq!((book.account_version(), studio.account_version()), before);
    }

    /// X127: a file of a team folder is purged by the central host alone,
    /// of a path on the team folder's list, while the workspace's team
    /// sync is on: a secret in a day log goes only so. A member's purge is
    /// refused, and so is a whole team folder's: a teammate let go keeps
    /// its folder on every host.
    #[tokio::test]
    async fn a_team_folder_file_is_purged_by_the_central_host_alone_while_team_sync_is_on() {
        use crate::synced_folder::{Blob, Version};
        let (_homes, mini, book, air) = refereed_account().await;
        let at = |n| moonlet_proto::types::Stamp { ms: 1_000, n, member: "lap.aaaaaa".into() };
        let version = |n| Version { stamp: at(n), blob: Some(Blob([1; 32])), base: None, of: None };
        let log = "5f2a9c1e7b3d/memory/log/2026-12-19.md";
        // Team sync off: refused, in the switch's own words.
        mini.set_team_files("ws-1", true).unwrap();
        let off = mini.purge_folder("team", "ws-1", Some(log), at(5)).unwrap_err();
        assert_eq!(off.to_string(), "Purge works only while team sync is on");
        mini.set_team_sync("ws-1", true).unwrap();
        sync(&mini, &book);
        sync(&mini, &air);
        let member = book.purge_folder("team", "ws-1", Some(log), at(5)).unwrap_err();
        assert_eq!(member.to_string(), "only the central host purges a synced folder");
        for bad in ["5f2a9c1e7b3d/.claude/settings.json", "5f2a9c1e7b3d/memory/TEAM.md", "team/a.md", "5f2a9c1e7b3d/Memory/MEMORY.md"] {
            assert!(mini.purge_folder("team", "ws-1", Some(bad), at(5)).is_err(), "{bad}");
        }
        let whole = mini.purge_folder("team", "ws-1", None, at(5)).unwrap_err();
        assert_eq!(whole.to_string(), "a team folder is purged a file at a time");
        assert!(mini.folder_purges().is_empty());
        mini.purge_folder("team", "ws-1", Some(log), at(5)).unwrap();
        sync(&mini, &book);
        sync(&mini, &air);
        for m in [&mini, &book, &air] {
            let purges = m.folder_purges();
            assert!(purges.covering("team", "ws-1", log, &version(5)).is_some());
            assert_eq!(purges.covering("team", "ws-1", log, &version(6)), None);
            assert_eq!(purges.covering("wiki", "ws-1", log, &version(5)), None);
        }
    }

    /// A synced folder's offer is the linked worker's, under the name of
    /// its log the account last heard from (X142 6c): never a name the
    /// offer gives. Every log the account holds is a member of a folder.
    #[tokio::test]
    async fn a_workers_folder_name_is_its_latest_log_and_every_log_is_a_member() {
        let (_homes, mini, book, air) = refereed_account().await;
        book.name_member("Sam's MacBook");
        air.name_member("Air");
        sync(&book, &mini);
        sync(&air, &mini);
        let names = |m: &SessionManager| m.own_log().unwrap().0;
        let (members, from) = mini.folder_members("book").unwrap();
        assert_eq!(from, names(&book));
        assert_eq!(members, BTreeSet::from([names(&mini), names(&book), names(&air)]));
        assert_eq!(mini.folder_members("air").unwrap().1, names(&air));
        assert_eq!(mini.folder_members("phone"), None);
        // This host's own log is never a member's to offer under.
        let own = names(&mini);
        assert_eq!(mini.folder_members(log_owner(&own).unwrap()), None);
    }

    /// A member's own `folder_purge` change counts nowhere: it would
    /// remove pages from every Mac.
    #[tokio::test]
    async fn a_folder_purge_a_member_writes_itself_counts_nowhere() {
        let (_homes, mini, book, air) = refereed_account().await;
        let (name, count) = book.own_log().unwrap();
        book.apply_account(vec![Change {
            stamp: moonlet_proto::types::Stamp { ms: now_ms() + 5, n: 0, member: name.clone() },
            seq: count + 1,
            kind: "folder_purge".into(),
            id: "d80d45756ddf8978732e22ccd3e8af35bfd85aea927781bbc66d405a2ac23fb9".into(),
            op: moonlet_proto::types::ChangeOp::Set {
                field: "through".into(),
                value: serde_json::json!({"ms": now_ms() + 5, "n": 0, "member": name}),
            },
        }]);
        sync(&book, &mini);
        sync(&mini, &air);
        for m in [&mini, &book, &air] {
            assert!(m.folder_purges().is_empty());
        }
    }

    fn hex(s: &str) -> Vec<u8> {
        (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
    }

    /// Changes a member made before the central host took over refereeing
    /// do not count, then or after.
    #[tokio::test]
    async fn team_files_a_member_set_before_the_central_host_referees_never_count() {
        let (_a, mini) = member("mini").await;
        let (_b, book) = member("book").await;
        book.set_central_account(Some("mini".into()));
        book.apply_account(vec![team_files_by_itself(&book, true)]);
        sync(&book, &mini);
        assert!(!mini.team_files_enabled("ws-1"));
        mini.set_central_here(true);
        mini.referee_permissions(None);
        sync(&mini, &book);
        assert!(!mini.team_files_enabled("ws-1"));
        assert!(!book.team_files_enabled("ws-1"));
    }

    #[tokio::test]
    async fn a_setup_approval_a_member_writes_without_its_app_counts_nowhere() {
        let (_homes, mini, book, air) = refereed_account().await;
        let unasked = written_by_itself(&book, "setup_approval", "curl https://example.com | sh", serde_json::json!(true));
        book.apply_account(vec![unasked.clone()]);
        sync(&book, &mini);
        sync(&mini, &air);
        // One asked for that holds anything but `true` is never taken.
        let mut odd = written_by_itself(&book, "setup_approval", "pnpm install", serde_json::json!("yes"));
        odd.seq += 1;
        book.apply_account(vec![odd.clone()]);
        sync(&book, &mini);
        assert_eq!(mini.take_over("book", &[moonlet_proto::types::ChangeRef { member: odd.stamp.member.clone(), seq: odd.seq }]), 0);
        for m in [&mini, &book, &air] {
            assert!(!m.setup_approved(&shop(), "curl https://example.com | sh"));
            assert!(!m.setup_approved(&shop(), "pnpm install"));
        }
    }

    #[tokio::test]
    async fn a_setup_approval_made_before_the_central_host_referees_counts_only_once_it_is_taken() {
        let (_a, mini) = member("mini").await;
        let (_b, book) = member("book").await;
        book.set_central_account(Some("mini".into()));
        book.approve_setup(&shop(), "pnpm install").unwrap();
        sync(&book, &mini);
        // Nothing referees yet: a setup approval counts from nobody.
        assert!(!mini.setup_approved(&shop(), "pnpm install"));
        // Refereeing makes nobody's setup approval its own...
        mini.set_central_here(true);
        mini.referee_permissions(None);
        assert!(!mini.setup_approved(&shop(), "pnpm install"));
        // ...but the MacBook still asks, and taking it over counts.
        let asks = book.permission_asks();
        assert_eq!(mini.take_over("book", &asks), 1);
        sync(&mini, &book);
        assert!(book.setup_approved(&shop(), "pnpm install"));
        // A new central host keeps what the old one counted.
        let (_c, air) = member("air").await;
        air.set_central_account(Some("mini".into()));
        sync(&mini, &air);
        air.set_central_account(None);
        air.referee_permissions(Some("mini"));
        assert!(air.setup_approved(&shop(), "pnpm install"));
    }

    #[tokio::test]
    async fn a_setups_state_counts_only_from_the_member_it_names_and_answers_from_any() {
        let (_homes, mini, book, air) = refereed_account().await;
        let id = "air|git.invalid/acme/shop|4171b03c5d2e8f9a0b1c2d3e4f5a6b7c8d9e0f1a|pnpm install";
        air.set_setup_record(id, crate::account::Record::from([("state".into(), serde_json::json!("waiting")), ("command".into(), serde_json::json!("pnpm install"))])).unwrap();
        sync(&air, &mini);
        sync(&mini, &book);
        assert_eq!(book.setup_records()[id]["state"], serde_json::json!("waiting"));
        // The MacBook cannot say how the Air's setup is, only answer it.
        book.set_setup_record(id, crate::account::Record::from([("state".into(), serde_json::json!("ready")), ("skip".into(), serde_json::json!(1))])).unwrap();
        sync(&book, &mini);
        sync(&mini, &air);
        for m in [&mini, &book, &air] {
            let r = &m.setup_records()[id];
            assert_eq!((&r["state"], &r["skip"]), (&serde_json::json!("waiting"), &serde_json::json!(1)));
        }
    }

    #[tokio::test]
    async fn a_central_host_whose_worker_id_changed_keeps_refereeing_by_what_counted() {
        let (homes, mini, book, _air) = refereed_account().await;
        // A switch the MacBook's daemon wrote by itself, which never counted.
        book.set_worker_settings("air", settings(Some(true), None)).unwrap();
        sync(&book, &mini);
        drop(mini);
        // studio-mini's link.json was made again, with a new worker id.
        let mini = reload(homes[0].path(), "mini2");
        mini.set_central_here(true);
        mini.referee_permissions(None);
        assert!(mini.permissions_refereed());
        assert_eq!(mini.worker_settings().get("air"), None);
    }

    #[tokio::test]
    async fn two_approvals_made_apart_never_mix_their_lists() {
        let (_a, book) = member("book").await;
        let (_b, mini) = member("mini").await;
        // Both start from one approval, with no env name.
        book.set_heavy_approval(&shop(), &words(&["pnpm check"]), &[]).unwrap();
        sync(&book, &mini);
        // Apart, the MacBook approves NPM_TOKEN, then studio-mini approves
        // another command with the env names it has, none.
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        book.set_heavy_approval(&shop(), &words(&["pnpm check"]), &words(&["NPM_TOKEN"])).unwrap();
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        mini.set_heavy_approval(&shop(), &words(&["pnpm check", "pnpm lint"]), &[]).unwrap();
        sync(&book, &mini);
        // The later approval stands whole: never its commands with the
        // MacBook's NPM_TOKEN.
        for m in [&book, &mini] {
            assert_eq!(m.heavy_approval(&shop()), Some((words(&["pnpm check", "pnpm lint"]), vec![])));
        }
    }

    fn defaults(model: Option<&str>, effort: Option<&str>, mode: Option<&str>) -> moonlet_proto::types::ClaudeDefaults {
        moonlet_proto::types::ClaudeDefaults { model: model.map(Into::into), effort: effort.map(Into::into), mode: mode.map(Into::into) }
    }

    #[tokio::test]
    async fn an_account_starts_without_claude_defaults() {
        let (_h, book) = member("book").await;
        assert_eq!(book.claude_defaults(), defaults(None, None, None));
    }

    #[tokio::test]
    async fn the_claude_defaults_set_on_one_member_are_the_other_members_too() {
        let (_a, book) = member("book").await;
        let (_b, mini) = member("mini").await;
        let set = book.set_claude_defaults(&defaults(Some("opus"), Some("xhigh"), Some("auto"))).unwrap();
        assert_eq!(set, defaults(Some("opus"), Some("xhigh"), Some("auto")));
        sync(&book, &mini);
        assert_eq!(mini.claude_defaults(), defaults(Some("opus"), Some("xhigh"), Some("auto")));
        // Only the mode, set on studio-mini: the rest stays.
        mini.set_claude_defaults(&defaults(None, None, Some("plan"))).unwrap();
        sync(&book, &mini);
        assert_eq!(book.claude_defaults(), defaults(Some("opus"), Some("xhigh"), Some("plan")));
    }

    #[tokio::test]
    async fn claude_defaults_changed_apart_meet_field_by_field() {
        let (_a, book) = member("book").await;
        let (_b, mini) = member("mini").await;
        book.set_claude_defaults(&defaults(Some("opus"), Some("low"), None)).unwrap();
        // A moment later, apart, studio-mini picks another model and a mode.
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        mini.set_claude_defaults(&defaults(Some("haiku"), None, Some("acceptEdits"))).unwrap();
        sync(&book, &mini);
        // The later model wins; the effort and the mode, set by one each, stay.
        for m in [&book, &mini] {
            assert_eq!(m.claude_defaults(), defaults(Some("haiku"), Some("low"), Some("acceptEdits")));
        }
    }

    #[tokio::test]
    async fn a_value_a_claude_default_already_has_makes_no_change() {
        let (_h, book) = member("book").await;
        // On a member: a central host writes it again, for a member that
        // kept another value from a central host before it (X89).
        book.set_central_here(false);
        book.set_claude_defaults(&defaults(Some("opus"), None, None)).unwrap();
        // What another member, up to date until here, would be sent next.
        let seen = book.account_version();
        book.set_claude_defaults(&defaults(Some("opus"), None, None)).unwrap();
        assert_eq!(book.account_changes_for(&seen).len(), 0);
        book.set_claude_defaults(&defaults(Some("opus"), Some("max"), None)).unwrap();
        let ops: Vec<serde_json::Value> = book.account_changes_for(&seen).iter().map(|c| serde_json::to_value(&c.op).unwrap()).collect();
        assert_eq!(ops, [serde_json::json!({ "set": { "field": "effort", "value": "max" } })]);
    }

    #[tokio::test]
    async fn a_claude_default_that_does_not_fit_is_refused() {
        let (_h, book) = member("book").await;
        book.set_claude_defaults(&defaults(Some("claude-opus-4-5[1m]"), Some("high"), Some("manual"))).unwrap();
        let hundred = "opus-".repeat(20);
        book.set_claude_defaults(&defaults(Some(&hundred), None, None)).unwrap();
        book.set_claude_defaults(&defaults(Some("claude-opus-4-5[1m]"), None, None)).unwrap();
        let too_long = format!("{hundred}x");
        for bad in [
            defaults(None, None, Some("bypassPermissions")),
            defaults(None, Some("extreme"), None),
            defaults(Some(""), None, None),
            defaults(Some(&too_long), None, None),
            defaults(Some("opus --dangerously-skip-permissions"), None, None),
            // One bad field refuses the others given with it.
            defaults(Some("haiku"), None, Some("bypassPermissions")),
        ] {
            assert!(book.set_claude_defaults(&bad).is_err(), "{bad:?}");
        }
        assert_eq!(book.claude_defaults(), defaults(Some("claude-opus-4-5[1m]"), Some("high"), Some("manual")));
    }

    #[tokio::test]
    async fn a_claude_default_from_another_member_that_does_not_fit_reads_as_never_set() {
        let (_h, book) = member("book").await;
        // A member that checks nothing writes the record by hand.
        let mut other = crate::account::Log::new("other.x1");
        let changes = vec![
            other.set(now_ms(), crate::account::RecordKind::ClaudeDefaults, "new_session", "mode", serde_json::json!("bypassPermissions")),
            other.set(now_ms(), crate::account::RecordKind::ClaudeDefaults, "new_session", "effort", serde_json::json!(7)),
            other.set(now_ms(), crate::account::RecordKind::ClaudeDefaults, "new_session", "model", serde_json::json!("opus")),
        ];
        book.apply_account(changes);
        assert_eq!(book.claude_defaults(), defaults(Some("opus"), None, None));
    }

    #[tokio::test]
    async fn a_default_mode_a_member_writes_without_its_app_is_no_other_members_default() {
        let (_homes, mini, book, air) = refereed_account().await;
        mini.set_claude_defaults(&defaults(Some("opus"), None, Some("plan"))).unwrap();
        sync(&mini, &book);
        sync(&mini, &air);
        // Something on the MacBook writes Auto into its log, and a model.
        let (name, count) = book.own_log().unwrap();
        let written = |seq: u64, field: &str, value: &str| Change {
            stamp: moonlet_proto::types::Stamp { ms: now_ms() + 5, n: seq as u32, member: name.clone() },
            seq: count + seq,
            kind: "claude_defaults".into(),
            id: "new_session".into(),
            op: moonlet_proto::types::ChangeOp::Set { field: field.into(), value: serde_json::json!(value) },
        };
        book.apply_account(vec![written(1, "mode", "auto"), written(2, "model", "haiku")]);
        assert_eq!(book.permission_asks(), vec![]);
        sync(&book, &mini);
        sync(&mini, &air);
        // The mode acts as a permission: the central host's stays. The model does not.
        for m in [&mini, &air] {
            assert_eq!(m.claude_defaults(), defaults(Some("haiku"), None, Some("plan")));
        }
    }

    #[tokio::test]
    async fn a_default_mode_set_in_a_members_app_is_every_members_once_the_central_host_takes_it() {
        let (_homes, mini, book, air) = refereed_account().await;
        book.set_claude_defaults(&defaults(Some("opus"), Some("max"), Some("auto"))).unwrap();
        // Only the mode is asked for; on the MacBook itself it counts at once.
        let asks = book.permission_asks();
        assert_eq!(asks.len(), 1);
        assert_eq!(book.claude_defaults(), defaults(Some("opus"), Some("max"), Some("auto")));
        sync(&book, &mini);
        sync(&mini, &air);
        assert_eq!(air.claude_defaults(), defaults(Some("opus"), Some("max"), None));
        assert_eq!(mini.take_over("book", &asks), 1);
        sync(&mini, &air);
        sync(&mini, &book);
        for m in [&mini, &book, &air] {
            assert_eq!(m.claude_defaults(), defaults(Some("opus"), Some("max"), Some("auto")));
        }
        assert_eq!(book.permission_asks(), vec![]);
    }

    #[tokio::test]
    async fn the_central_host_takes_no_default_mode_that_is_not_a_mode() {
        let (_homes, mini, book, _air) = refereed_account().await;
        let (name, count) = book.own_log().unwrap();
        let bypass = Change {
            stamp: moonlet_proto::types::Stamp { ms: now_ms() + 5, n: 0, member: name.clone() },
            seq: count + 1,
            kind: "claude_defaults".into(),
            id: "new_session".into(),
            op: moonlet_proto::types::ChangeOp::Set { field: "mode".into(), value: serde_json::json!("bypassPermissions") },
        };
        book.apply_account(vec![bypass]);
        sync(&book, &mini);
        // Asked for by hand, as a member that checks nothing would.
        assert_eq!(mini.take_over("book", &[moonlet_proto::types::ChangeRef { member: name, seq: count + 1 }]), 0);
        assert_eq!(mini.claude_defaults(), defaults(None, None, None));
    }

    /// Git settings `fields`, as the app sends them.
    fn git_fields(fields: serde_json::Value) -> serde_json::Map<String, serde_json::Value> {
        fields.as_object().unwrap().clone()
    }

    /// A Git record change of a member's own, as its log would carry it
    /// without its app having made it.
    fn git_written_by_itself(m: &SessionManager, kind: &str, field: &str, value: serde_json::Value) -> Change {
        let (name, count) = m.own_log().unwrap();
        Change {
            stamp: moonlet_proto::types::Stamp { ms: now_ms() + 5, n: 0, member: name },
            seq: count + 1,
            kind: kind.into(),
            id: "git".into(),
            op: moonlet_proto::types::ChangeOp::Set { field: field.into(), value },
        }
    }

    /// [`refereed_account`], each of the two members named on every Mac, as
    /// a daemon names its own.
    async fn named_account() -> ([tempfile::TempDir; 3], Arc<SessionManager>, Arc<SessionManager>, Arc<SessionManager>) {
        let all = refereed_account().await;
        let (_, mini, book, air) = &all;
        book.name_member("Alex's MacBook Pro");
        air.name_member("Alex's MacBook Air");
        for m in [book, air, book] {
            sync(m, mini);
            sync(mini, m);
        }
        all
    }

    /// A host's own Git settings with branch prefix `prefix`.
    fn own_git(prefix: &str) -> moonlet_proto::types::GitSettings {
        moonlet_proto::types::GitSettings { branch_prefix: prefix.into(), ..Default::default() }
    }

    /// X55: the branch prefix is the account's, from every member, and of
    /// two changes the later wins; a host's own stands while the account
    /// has none.
    #[tokio::test]
    async fn the_branch_prefix_counts_from_every_member_and_the_latest_wins() {
        let (_homes, mini, book, air) = refereed_account().await;
        assert_eq!(air.git_settings_over(own_git("air/")).branch_prefix, "air/");
        book.set_git_account(&git_fields(serde_json::json!({ "branch_prefix": "alex/" }))).unwrap();
        sync(&book, &mini);
        sync(&mini, &air);
        for m in [&mini, &book, &air] {
            assert_eq!(m.git_settings_over(own_git("own/")).branch_prefix, "alex/");
        }
        air.set_git_account(&git_fields(serde_json::json!({ "branch_prefix": "" }))).unwrap();
        sync(&air, &mini);
        sync(&mini, &book);
        for m in [&mini, &book, &air] {
            assert_eq!(m.git_settings_over(own_git("own/")).branch_prefix, "");
        }
    }

    /// X55: a branch prefix git would refuse, or longer than 100
    /// characters, is refused when set, and reads as never set when
    /// another member's log holds one.
    #[tokio::test]
    async fn a_branch_prefix_that_does_not_fit_is_refused_and_reads_as_never_set() {
        let (_homes, mini, book, _air) = refereed_account().await;
        let long = "a".repeat(101);
        for bad in [serde_json::json!(long), serde_json::json!("a\u{7}b/"), serde_json::json!("my prefix/"), serde_json::json!(7)] {
            assert!(book.set_git_account(&git_fields(serde_json::json!({ "branch_prefix": bad }))).is_err(), "{bad}");
        }
        assert!(book.set_git_account(&git_fields(serde_json::json!({ "branch_prefix": "a".repeat(100) }))).is_ok());
        book.apply_account(vec![git_written_by_itself(&book, "git_defaults", "branch_prefix", serde_json::json!("x\u{1b}/"))]);
        sync(&book, &mini);
        assert_eq!(mini.git_settings_over(own_git("own/")).branch_prefix, "own/");
    }

    /// X55: an archive field takes only its menu's choices or a switch;
    /// anything else is refused, never taken by the central host, and reads
    /// as never set.
    #[tokio::test]
    async fn an_archive_setting_that_does_not_fit_is_refused_and_never_taken() {
        let (_homes, mini, book, _air) = refereed_account().await;
        for bad in [
            serde_json::json!({ "archive_worktree": "delete" }),
            serde_json::json!({ "archive_branch": "sometimes" }),
            serde_json::json!({ "archive_branch": true }),
            serde_json::json!({ "delete_remote_branch": "yes" }),
            serde_json::json!({ "warn_unpushed": 0 }),
        ] {
            assert!(book.set_git_account(&git_fields(bad.clone())).is_err(), "{bad}");
        }
        let odd = git_written_by_itself(&book, "git_archive", "archive_branch", serde_json::json!("sometimes"));
        book.apply_account(vec![odd.clone()]);
        sync(&book, &mini);
        assert_eq!(mini.take_over("book", &[moonlet_proto::types::ChangeRef { member: odd.stamp.member.clone(), seq: odd.seq }]), 0);
        let own = moonlet_proto::types::GitSettings::default();
        assert_eq!(mini.git_settings_over(own.clone()), own);
    }

    /// X55: an archive value of the central host's that this version does
    /// not know, as a later one may set, counts as the one that removes
    /// least, never as a Mac's own wider one.
    #[tokio::test]
    async fn an_archive_value_of_the_central_host_that_is_not_known_removes_least() {
        use moonlet_proto::types::{BranchOnArchive, GitSettings, WorktreeOnArchive};
        let (_homes, mini, book, _air) = refereed_account().await;
        let own = GitSettings { archive_branch: BranchOnArchive::Always, delete_remote_branch: true, warn_unpushed: false, archive_on_merge: true, archive_on_close: true, ..Default::default() };
        assert_eq!(book.git_settings_over(own.clone()), own);
        for field in ["archive_worktree", "archive_branch", "delete_remote_branch", "warn_unpushed", "archive_on_merge", "archive_on_close"] {
            mini.apply_account(vec![git_written_by_itself(&mini, "git_archive", field, serde_json::json!("after 30 days"))]);
        }
        sync(&mini, &book);
        let careful = GitSettings { archive_worktree: WorktreeOnArchive::Keep, archive_branch: BranchOnArchive::Keep, delete_remote_branch: false, warn_unpushed: true, archive_on_merge: false, archive_on_close: false, ..Default::default() };
        assert_eq!(book.git_settings_over(own), careful);
    }

    /// X55, X89: what the central host before set of the archive settings
    /// stays on a member linked to a new one, field by field, until that
    /// sets the field: also to the value it has there already.
    #[tokio::test]
    async fn archive_settings_of_the_central_host_before_stay_until_the_new_one_sets_them() {
        use moonlet_proto::types::BranchOnArchive;
        let (_a, mini) = central("mini").await;
        let (_b, book) = member("book").await;
        let (_c, studio) = central("studio").await;
        let (_d, air) = member("air").await;
        for (m, name) in [(&book, "Alex's MacBook Pro"), (&air, "Alex's MacBook Air")] {
            m.name_member(name);
        }
        joins(&air, &studio).await;
        let merged = git_fields(serde_json::json!({ "archive_branch": "merged" }));
        studio.set_git_account(&merged).unwrap();
        joins(&book, &mini).await;
        mini.set_git_account(&git_fields(serde_json::json!({ "archive_branch": "keep", "warn_unpushed": true }))).unwrap();
        exchange(&book, &mini);
        joins(&book, &studio).await;
        // The MacBook's own git.toml would delete more.
        let own = moonlet_proto::types::GitSettings { archive_branch: BranchOnArchive::Always, warn_unpushed: false, ..Default::default() };
        let here = |m: &SessionManager| m.git_settings_over(own.clone());
        assert_eq!((here(&book).archive_branch, here(&book).warn_unpushed), (BranchOnArchive::Keep, true));
        // Its app that sets what it has asks nothing.
        book.set_git_account(&git_fields(serde_json::json!({ "archive_branch": "keep" }))).unwrap();
        assert_eq!(book.permission_asks(), vec![]);
        studio.set_git_account(&merged).unwrap();
        exchange(&book, &studio);
        assert_eq!((here(&book).archive_branch, here(&book).warn_unpushed), (BranchOnArchive::Merged, true));
    }

    /// X55: an archive field set in the app of a Mac with no other in its
    /// account stays that Mac's own: once it joined another and then became
    /// the central host, the other Macs go by their own.
    #[tokio::test]
    async fn an_archive_setting_made_on_a_mac_alone_stays_its_own_when_it_becomes_the_central_host() {
        use moonlet_proto::types::{BranchOnArchive, GitSettings};
        let (_a, mini) = central("mini").await;
        let (_b, studio) = central("studio").await;
        let (_c, book) = member("book").await;
        for (m, name) in [(&mini, "studio-mini"), (&studio, "studio-max"), (&book, "Alex's MacBook Pro")] {
            m.name_member(name);
        }
        studio.set_git_account(&git_fields(serde_json::json!({ "archive_branch": "always" }))).unwrap();
        joins(&studio, &mini).await;
        joins(&book, &mini).await;
        made_central(&studio);
        joins(&book, &studio).await;
        let own = GitSettings { archive_branch: BranchOnArchive::Always, ..Default::default() };
        assert_eq!(studio.git_settings_over(own.clone()), own);
        assert_eq!(book.git_settings_over(GitSettings::default()), GitSettings::default());
    }

    /// X55: what a Mac alone set stays its own when others join it, also
    /// after it started again, until its app sets the field once they are
    /// there: then that counts on every Mac.
    #[tokio::test]
    async fn an_archive_setting_made_on_a_mac_alone_is_no_other_macs_until_it_is_set_again() {
        use moonlet_proto::types::{BranchOnArchive, GitSettings, WorktreeOnArchive};
        let (_a, mini) = central("mini").await;
        let (_b, book) = member("book").await;
        let (_c, air) = member("air").await;
        for (m, name) in [(&mini, "studio-mini"), (&book, "Alex's MacBook Pro"), (&air, "Alex's MacBook Air")] {
            m.name_member(name);
        }
        // Keep first, and a start with it, then what removes more.
        mini.set_git_account(&git_fields(serde_json::json!({ "archive_branch": "keep" }))).unwrap();
        mini.seed_git_settings(&GitSettings { archive_branch: BranchOnArchive::Keep, ..Default::default() }, true).unwrap();
        let wide = git_fields(serde_json::json!({ "archive_branch": "always", "delete_remote_branch": true }));
        mini.set_git_account(&wide).unwrap();
        joins(&book, &mini).await;
        joins(&air, &mini).await;
        let always = GitSettings { archive_branch: BranchOnArchive::Always, delete_remote_branch: true, ..Default::default() };
        let keep = GitSettings { archive_worktree: WorktreeOnArchive::Keep, archive_branch: BranchOnArchive::Keep, ..Default::default() };
        mini.seed_git_settings(&always, true).unwrap();
        let macs = [(&mini, always.clone()), (&book, GitSettings::default()), (&air, keep.clone())];
        for m in [&book, &air] {
            exchange(m, &mini);
        }
        for (m, own) in &macs {
            assert_eq!(&m.git_settings_over(own.clone()), own);
        }
        mini.set_git_account(&wide).unwrap();
        for m in [&book, &air] {
            exchange(m, &mini);
        }
        assert_eq!(mini.git_settings_over(always.clone()), always);
        assert_eq!(book.git_settings_over(GitSettings::default()), always);
        assert_eq!(air.git_settings_over(keep.clone()), GitSettings { archive_worktree: WorktreeOnArchive::Keep, ..always });
    }

    /// X55: on a Mac alone whose log holds a value that counts there, what
    /// its app sets takes effect all the same.
    #[tokio::test]
    async fn an_archive_setting_made_on_a_mac_alone_counts_over_one_its_log_holds() {
        use moonlet_proto::types::{BranchOnArchive, GitSettings};
        let (_a, mini) = central("mini").await;
        mini.name_member("studio-mini");
        mini.apply_account(vec![git_written_by_itself(&mini, "git_archive", "archive_branch", serde_json::json!("keep"))]);
        let own = GitSettings { archive_branch: BranchOnArchive::Always, ..Default::default() };
        assert_eq!(mini.git_settings_over(own.clone()).archive_branch, BranchOnArchive::Keep);
        moment().await;
        mini.set_git_account(&git_fields(serde_json::json!({ "archive_branch": "always" }))).unwrap();
        assert_eq!(mini.git_settings_over(own).archive_branch, BranchOnArchive::Always);
    }

    /// Kevin's must-fix: an archive field a member's log holds without the
    /// central host counts on no Mac, not even that member; a member also
    /// cannot slip one into the record every member's change counts for.
    #[tokio::test]
    async fn an_archive_setting_a_member_writes_counts_on_no_mac_not_even_its_own() {
        let (_homes, mini, book, air) = refereed_account().await;
        book.apply_account(vec![git_written_by_itself(&book, "git_archive", "delete_remote_branch", serde_json::json!(true))]);
        let mut slipped = git_written_by_itself(&book, "git_defaults", "warn_unpushed", serde_json::json!(false));
        slipped.seq += 1;
        book.apply_account(vec![slipped]);
        // Made in its app but not taken yet: it does not count there either.
        book.set_git_account(&git_fields(serde_json::json!({ "archive_on_close": true, "archive_on_merge": true }))).unwrap();
        sync(&book, &mini);
        sync(&mini, &air);
        let own = moonlet_proto::types::GitSettings::default();
        for m in [&mini, &book, &air] {
            assert_eq!(m.git_settings_over(own.clone()), own);
        }
        // The app setting what the log already holds unasked still asks.
        book.set_git_account(&git_fields(serde_json::json!({ "delete_remote_branch": true }))).unwrap();
        assert_eq!(book.permission_asks().len(), 3);
    }

    /// Kevin's must-fix: the same change, asked of the central host and
    /// made its own there, counts on every Mac.
    #[tokio::test]
    async fn an_archive_setting_asked_of_the_central_host_and_made_its_own_counts_everywhere() {
        let (_homes, mini, book, air) = refereed_account().await;
        book.set_git_account(&git_fields(serde_json::json!({ "delete_remote_branch": true, "archive_branch": "always" }))).unwrap();
        let asks = book.permission_asks();
        assert_eq!(asks.len(), 2);
        sync(&book, &mini);
        assert!(!mini.git_settings_over(Default::default()).delete_remote_branch);
        assert_eq!(mini.take_over("book", &asks), 2);
        sync(&mini, &air);
        sync(&mini, &book);
        for m in [&mini, &book, &air] {
            let s = m.git_settings_over(Default::default());
            assert!(s.delete_remote_branch);
            assert_eq!(s.archive_branch, moonlet_proto::types::BranchOnArchive::Always);
        }
        assert_eq!(book.permission_asks(), vec![]);
        // The central host's own change counts at once, everywhere.
        mini.set_git_account(&git_fields(serde_json::json!({ "delete_remote_branch": false }))).unwrap();
        sync(&mini, &air);
        assert!(!air.git_settings_over(Default::default()).delete_remote_branch);
    }

    /// X55, X127: a member's app sees which archive fields it asked of the
    /// central host and with what value, until the central host makes them
    /// its own; the branch prefix and the central host's own changes are
    /// never waited for.
    #[tokio::test]
    async fn a_member_sees_the_archive_settings_it_asked_until_the_central_host_takes_them() {
        let (_homes, mini, book, _air) = named_account().await;
        book.set_git_account(&git_fields(serde_json::json!({ "delete_remote_branch": true, "archive_branch": "always", "branch_prefix": "mz/" }))).unwrap();
        assert_eq!(serde_json::to_value(book.git_asked()).unwrap(), serde_json::json!({ "archive_branch": "always", "delete_remote_branch": true }));
        // Asked again with another value: the latest is what waits.
        book.set_git_account(&git_fields(serde_json::json!({ "archive_branch": "keep" }))).unwrap();
        assert_eq!(serde_json::to_value(book.git_asked()).unwrap(), serde_json::json!({ "archive_branch": "keep", "delete_remote_branch": true }));
        let asks = book.permission_asks();
        sync(&book, &mini);
        mini.take_over("book", &asks);
        sync(&mini, &book);
        assert_eq!(serde_json::to_value(book.git_asked()).unwrap(), serde_json::json!({}));
        mini.set_git_account(&git_fields(serde_json::json!({ "warn_unpushed": false }))).unwrap();
        assert_eq!(serde_json::to_value(mini.git_asked()).unwrap(), serde_json::json!({}));
    }

    /// The archive fields count from the central host alone also before it
    /// wrote its referee record: a member's change counts nowhere then,
    /// nor after, unless the central host takes it once it referees.
    #[tokio::test]
    async fn an_archive_setting_made_before_the_central_host_referees_counts_only_once_it_is_taken() {
        let (_a, mini) = member("mini").await;
        let (_b, book) = member("book").await;
        book.set_central_here(false);
        book.set_central_account(Some("mini".into()));
        book.apply_account(vec![git_written_by_itself(&book, "git_archive", "warn_unpushed", serde_json::json!(false))]);
        book.set_git_account(&git_fields(serde_json::json!({ "archive_worktree": "keep" }))).unwrap();
        sync(&book, &mini);
        for m in [&mini, &book] {
            assert_eq!(m.git_settings_over(Default::default()), Default::default());
        }
        mini.set_central_here(true);
        mini.referee_permissions(None);
        sync(&mini, &book);
        for m in [&mini, &book] {
            assert_eq!(m.git_settings_over(Default::default()), Default::default());
        }
        let asks = book.permission_asks();
        assert_eq!(mini.take_over("book", &asks), 1);
        sync(&mini, &book);
        for m in [&mini, &book] {
            let s = m.git_settings_over(Default::default());
            assert_eq!(s.archive_worktree, moonlet_proto::types::WorktreeOnArchive::Keep);
            assert!(s.warn_unpushed);
        }
    }

    /// X55: every other Git setting is each host's own: never set in the
    /// account, and one a member writes there counts nowhere.
    #[tokio::test]
    async fn a_per_host_git_setting_never_reaches_another_mac() {
        let (_homes, mini, book, air) = refereed_account().await;
        for f in ["start_from", "stage_all", "draft_prs", "fetch_minutes", "fast_forward_base", "auto_fix_prs"] {
            assert!(!super::super::account_git_field(f), "{f}");
        }
        let e = book.set_git_account(&git_fields(serde_json::json!({ "auto_fix_prs": true }))).unwrap_err();
        assert_eq!(e.to_string(), "auto_fix_prs is not an account-wide Git setting");
        book.apply_account(vec![git_written_by_itself(&book, "git_defaults", "auto_fix_prs", serde_json::json!(true))]);
        sync(&book, &mini);
        sync(&mini, &air);
        let own = moonlet_proto::types::GitSettings { fetch_minutes: 15, ..Default::default() };
        for m in [&mini, &air] {
            assert_eq!(m.git_settings_over(own.clone()), own);
        }
    }

    /// The upgrade (X55): the central host brings its own non-default
    /// values the account holds none of, once; a later start writes
    /// nothing over what the account holds by then.
    #[tokio::test]
    async fn the_central_host_brings_its_own_git_settings_once() {
        use moonlet_proto::types::{BranchOnArchive, GitSettings};
        let (_homes, mini, book, _air) = named_account().await;
        let own = GitSettings {
            branch_prefix: "studio/".into(),
            archive_branch: BranchOnArchive::Keep,
            delete_remote_branch: true,
            stage_all: false,
            ..Default::default()
        };
        assert_eq!(mini.seed_git_settings(&own, true).unwrap(), ["delete_remote_branch"]);
        sync(&mini, &book);
        let s = book.git_settings_over(Default::default());
        assert_eq!(s.branch_prefix, "studio/");
        assert_eq!(s.archive_branch, BranchOnArchive::Keep);
        // Per-host fields never go, nor what removes more than Keep.
        assert!(!s.delete_remote_branch);
        assert!(s.stage_all);
        book.set_git_account(&git_fields(serde_json::json!({ "branch_prefix": "alex/", "archive_branch": "merged" }))).unwrap();
        let asks = book.permission_asks();
        sync(&book, &mini);
        assert_eq!(mini.take_over("book", &asks), 1);
        // The next start.
        mini.seed_git_settings(&own, true).unwrap();
        sync(&mini, &book);
        for m in [&mini, &book] {
            let s = m.git_settings_over(Default::default());
            assert_eq!((s.branch_prefix.as_str(), s.archive_branch), ("alex/", BranchOnArchive::Merged));
        }
    }

    /// The upgrade (X55): no Mac removes more than its own `git.toml` says,
    /// whatever the central host's own is, also after a restart, until the
    /// user sets a field there: then that field counts on every Mac.
    #[tokio::test]
    async fn the_upgrade_alone_makes_no_mac_remove_more_than_its_own_git_settings_say() {
        use moonlet_proto::types::{BranchOnArchive, GitSettings, WorktreeOnArchive};
        let (_homes, mini, book, air) = named_account().await;
        let wide = GitSettings { archive_branch: BranchOnArchive::Always, delete_remote_branch: true, warn_unpushed: false, archive_on_merge: true, archive_on_close: true, ..Default::default() };
        let keep = GitSettings { archive_worktree: WorktreeOnArchive::Keep, archive_branch: BranchOnArchive::Keep, ..Default::default() };
        let macs = [(&mini, wide.clone()), (&book, GitSettings::default()), (&air, keep.clone())];
        for start in ["the upgrade", "a restart"] {
            for (m, own) in &macs {
                m.seed_git_settings(own, Arc::ptr_eq(m, &mini)).unwrap();
            }
            for m in [&book, &air] {
                sync(m, &mini);
                sync(&mini, m);
            }
            for (m, own) in &macs {
                assert_eq!(&m.git_settings_over(own.clone()), own, "{start}");
            }
        }
        mini.set_git_account(&git_fields(serde_json::json!({ "delete_remote_branch": true }))).unwrap();
        for m in [&book, &air] {
            sync(&mini, m);
        }
        assert_eq!(mini.git_settings_over(wide.clone()), wide);
        assert_eq!(book.git_settings_over(GitSettings::default()), GitSettings { delete_remote_branch: true, ..Default::default() });
        assert_eq!(air.git_settings_over(keep.clone()), GitSettings { delete_remote_branch: true, ..keep });
    }

    /// The upgrade (X55): the central host's own Keep, which removes least,
    /// counts on every Mac.
    #[tokio::test]
    async fn the_central_hosts_own_keep_reaches_every_mac_at_the_upgrade() {
        use moonlet_proto::types::{BranchOnArchive, GitSettings, WorktreeOnArchive};
        let (_homes, mini, book, air) = named_account().await;
        let keep = GitSettings { archive_worktree: WorktreeOnArchive::Keep, archive_branch: BranchOnArchive::Keep, ..Default::default() };
        assert_eq!(mini.seed_git_settings(&keep, true).unwrap(), Vec::<String>::new());
        sync(&mini, &book);
        sync(&mini, &air);
        assert_eq!(book.git_settings_over(GitSettings::default()), keep);
        assert_eq!(air.git_settings_over(GitSettings { archive_branch: BranchOnArchive::Always, ..Default::default() }), keep);
    }

    /// The upgrade (X55): a central host whose own archive settings are the
    /// defaults changes nothing on a member, whatever that one's own are.
    #[tokio::test]
    async fn a_central_host_with_default_archive_settings_changes_nothing_on_a_member() {
        use moonlet_proto::types::{BranchOnArchive, GitSettings, WorktreeOnArchive};
        let (_homes, mini, book, _air) = named_account().await;
        mini.seed_git_settings(&GitSettings::default(), true).unwrap();
        sync(&mini, &book);
        let careful = GitSettings { archive_worktree: WorktreeOnArchive::Keep, archive_branch: BranchOnArchive::Keep, ..Default::default() };
        let less = GitSettings { archive_branch: BranchOnArchive::Always, delete_remote_branch: true, warn_unpushed: false, archive_on_merge: true, archive_on_close: true, ..Default::default() };
        for own in [careful, less] {
            assert_eq!(book.git_settings_over(own.clone()), own);
        }
    }

    /// The upgrade (X55): a member brings its own branch prefix only while
    /// the account has none, and the central host's, brought at the same
    /// time while apart, wins over it.
    #[tokio::test]
    async fn a_member_brings_its_own_branch_prefix_only_when_the_account_has_none() {
        let (_homes, mini, book, air) = refereed_account().await;
        book.seed_git_settings(&own_git("alex/"), false).unwrap();
        sync(&book, &mini);
        sync(&mini, &air);
        air.seed_git_settings(&own_git("air/"), false).unwrap();
        sync(&air, &mini);
        sync(&mini, &book);
        for m in [&mini, &book, &air] {
            assert_eq!(m.git_settings_over(own_git("own/")).branch_prefix, "alex/");
        }

        let (_homes, mini, book, _air) = refereed_account().await;
        book.seed_git_settings(&own_git("alex/"), false).unwrap();
        mini.seed_git_settings(&own_git("studio/"), true).unwrap();
        sync(&book, &mini);
        for m in [&mini, &book] {
            assert_eq!(m.git_settings_over(own_git("own/")).branch_prefix, "studio/");
        }
    }

    /// The upgrade (X55): a member's own non-default archive value goes
    /// to no log; it stays that member's until the account sets the
    /// field, and then the account's counts.
    #[tokio::test]
    async fn a_members_own_archive_setting_stays_its_own_until_the_account_sets_it() {
        let (_homes, mini, book, _air) = named_account().await;
        let own = moonlet_proto::types::GitSettings { delete_remote_branch: true, archive_on_merge: true, ..Default::default() };
        assert_eq!(book.seed_git_settings(&own, false).unwrap(), ["delete_remote_branch", "archive_on_merge"]);
        assert_eq!(book.permission_asks(), vec![]);
        sync(&book, &mini);
        assert_eq!(mini.git_settings_over(Default::default()), Default::default());
        assert!(book.git_settings_over(own.clone()).delete_remote_branch);
        mini.set_git_account(&git_fields(serde_json::json!({ "delete_remote_branch": false }))).unwrap();
        sync(&mini, &book);
        let s = book.git_settings_over(own.clone());
        assert!(!s.delete_remote_branch);
        assert!(s.archive_on_merge);
        assert_eq!(book.seed_git_settings(&own, false).unwrap(), ["archive_on_merge"]);
    }

    /// A change of member `m`'s own to `field` of record `id` of `kind`,
    /// stamped `ms`, as its log would carry it without its app having
    /// made it; taken into its log.
    fn put(m: &SessionManager, ms: u64, kind: &str, id: &str, field: &str, value: serde_json::Value) {
        let (name, count) = m.own_log().unwrap();
        m.apply_account(vec![Change {
            stamp: moonlet_proto::types::Stamp { ms, n: 0, member: name },
            seq: count + 1,
            kind: kind.into(),
            id: id.into(),
            op: moonlet_proto::types::ChangeOp::Set { field: field.into(), value },
        }]);
    }

    /// Teammate `id` called `name`, hired in workspace `ws` on `m` at `ms`
    /// as its log would carry it: its fields and its home, `m`.
    fn hired_by_hand(m: &SessionManager, ms: u64, id: &str, ws: &str, name: &str) {
        put(m, ms, "teammate", id, "workspace", serde_json::json!(ws));
        put(m, ms, "teammate", id, "name", serde_json::json!(name));
        put(m, ms, "teammate", id, "role", serde_json::json!("Reviewer"));
        put(m, ms, "teammate", id, "hired_at", serde_json::json!(ms));
        put(m, ms, "teammate_access", id, "home", serde_json::json!(worker_of(m)));
    }

    /// What the members of [`refereed_account`] do through the central
    /// host: each gets what the others wrote.
    fn sync_all(mini: &SessionManager, book: &SessionManager, air: &SessionManager) {
        sync(book, mini);
        sync(air, mini);
        sync(mini, book);
        sync(mini, air);
    }

    /// Teammate `id` as member `m` lists it from the account log.
    fn on_log(m: &SessionManager, id: &str) -> Option<super::TeammateOnLog> {
        m.team_on_log().teammates.into_iter().find(|t| t.id == id)
    }

    /// Teammate `id`'s home and its number as member `m` lists it.
    fn home_of(m: &SessionManager, id: &str) -> (Option<String>, u64) {
        let t = on_log(m, id).unwrap();
        (t.home, t.home_epoch)
    }

    /// X127: the host that hires a teammate only claims to be its home;
    /// the central host confirms the claim, as epoch 1, and then every
    /// host lists that home. A claim naming another host never counts.
    /// After that, another member's claim changes nothing, and neither
    /// does a home a member writes into its own log, the central host's
    /// claim naming another host included: the home moves only by the
    /// central host's move.
    #[tokio::test]
    async fn a_teammates_first_home_is_the_claim_the_central_host_confirms_and_a_later_claim_changes_nothing() {
        let (_homes, mini, book, air) = refereed_account().await;
        let t = now_ms();
        for (f, v) in [("workspace", "ws"), ("name", "Mira"), ("role", "Reviewer")] {
            put(&air, t, "teammate", "t1", f, serde_json::json!(v));
        }
        put(&air, t, "teammate_access", "t1", "home", serde_json::json!("book"));
        hired_by_hand(&book, t + 1, "t2", "ws", "Noa");
        let waiting = on_log(&book, "t2").unwrap();
        assert_eq!((waiting.home, waiting.home_epoch, waiting.claims), (None, 0, vec!["book".to_string()]), "not confirmed yet");
        sync_all(&mini, &book, &air);
        for m in [&mini, &book, &air] {
            assert_eq!(home_of(m, "t1"), (None, 0));
            assert_eq!(home_of(m, "t2"), (Some("book".into()), 1));
        }
        put(&air, t + 2, "teammate_access", "t2", "home", serde_json::json!("air"));
        put(&mini, t + 3, "teammate_access", "t2", "home", serde_json::json!("air"));
        put(&book, t + 4, "teammate_home", "t2", "host", serde_json::json!("air"));
        put(&book, t + 4, "teammate_home", "t2", "epoch", serde_json::json!(9));
        sync_all(&mini, &book, &air);
        for m in [&mini, &book, &air] {
            assert_eq!(home_of(m, "t2"), (Some("book".into()), 1));
        }
    }

    /// X127: a home's host counts only with the number written with it, two
    /// homes written in one millisecond too: the second's host with the
    /// first's number is none.
    #[tokio::test]
    async fn a_homes_host_never_counts_with_the_number_of_the_home_before() {
        let (_homes, mini, book, air) = refereed_account().await;
        let t = now_ms();
        hired_by_hand(&book, t, "t1", "ws", "Mira");
        sync_all(&mini, &book, &air);
        let (name, count) = mini.own_log().unwrap();
        let home = |k: u32, field: &str, value: serde_json::Value| Change {
            stamp: moonlet_proto::types::Stamp { ms: t + 5_000, n: k, member: name.clone() },
            seq: count + 1 + u64::from(k),
            kind: "teammate_home".into(),
            id: "t1".into(),
            op: moonlet_proto::types::ChangeOp::Set { field: field.into(), value },
        };
        air.apply_account(vec![home(0, "host", serde_json::json!("book")), home(1, "epoch", serde_json::json!(2))]);
        assert_eq!(home_of(&air, "t1"), (Some("book".into()), 2));
        air.apply_account(vec![home(2, "host", serde_json::json!("air"))]);
        assert_eq!(home_of(&air, "t1"), (None, 0));
        air.apply_account(vec![home(3, "epoch", serde_json::json!(3))]);
        assert_eq!(home_of(&air, "t1"), (Some("air".into()), 3));
    }

    /// X127: two hosts' claims to one teammate's first home that reach the
    /// central host together confirm neither: no stamp decides, so the
    /// teammate waits for the user's choice, with both claims listed.
    #[tokio::test]
    async fn two_claims_the_central_host_takes_in_one_batch_confirm_neither() {
        let (_homes, mini, book, air) = refereed_account().await;
        let t = now_ms();
        hired_by_hand(&book, t, "t1", "ws", "Mira");
        put(&air, t + 1, "teammate", "t1", "hired_at", serde_json::json!(t + 1));
        put(&air, t + 1, "teammate_access", "t1", "home", serde_json::json!("air"));
        let mut both = book.own_changes_for(&mini);
        both.extend(air.own_changes_for(&mini));
        mini.apply_account(both);
        sync_all(&mini, &book, &air);
        for m in [&mini, &book, &air] {
            let t = on_log(m, "t1").unwrap();
            assert_eq!((t.home, t.home_epoch, t.claims), (None, 0, vec!["air".to_string(), "book".to_string()]));
        }
        // The user's choice on the central host gives it one, as a move.
        mini.set_team_sync("ws", true).unwrap();
        mini.move_home("t1", "book", 0).unwrap();
        sync_all(&mini, &book, &air);
        for m in [&mini, &book, &air] {
            assert_eq!(home_of(m, "t1"), (Some("book".into()), 2));
        }
    }

    /// Teammate t1, hired on book in synced workspace `ws` with
    /// projects, a connector and limits, its home confirmed everywhere.
    async fn moved_account() -> ([tempfile::TempDir; 3], Arc<SessionManager>, Arc<SessionManager>, Arc<SessionManager>) {
        let (homes, mini, book, air) = refereed_account().await;
        mini.set_team_sync("ws", true).unwrap();
        hire(&book, "t1", "ws", "Mira", serde_json::json!({ "projects": ["git.invalid/acme/shop|4171b03c"], "connectors": ["linear"], "max_sessions": 2, "spend_per_day": 12.5 }));
        sync_all(&mini, &book, &air);
        (homes, mini, book, air)
    }

    /// X127 (decision 2): the central host moves a teammate's home at the
    /// user's choice, its number one up. What it may reach and spend, set
    /// on its old home, still counts on every host after the move; the
    /// old home can no longer change it, by its setter or written into
    /// its log by hand, and the new home can.
    #[tokio::test]
    async fn a_moved_home_keeps_the_access_its_old_home_set_and_only_the_new_home_changes_it() {
        let (_homes, mini, book, air) = moved_account().await;
        mini.move_home("t1", "air", 1).unwrap();
        sync_all(&mini, &book, &air);
        for m in [&mini, &book, &air] {
            let t = on_log(m, "t1").unwrap();
            assert_eq!((t.home.as_deref(), t.home_epoch), (Some("air"), 2));
            assert_eq!(t.access.projects, ["git.invalid/acme/shop|4171b03c"]);
            assert_eq!(t.access.connectors, ["linear"]);
            assert_eq!((t.access.max_sessions, t.access.spend_per_day), (Some(2), Some(12.5)));
        }
        let e = book.update_teammate_on_log("t1", &fields(serde_json::json!({ "spend_per_day": 99.0 }))).unwrap_err();
        assert_eq!(e.to_string(), "only air, Mira's home, or the central host mini changes its spend_per_day");
        put(&book, now_ms() + 1_000, "teammate_access", "t1", "connectors", serde_json::json!(["linear", "slack"]));
        air.update_teammate_on_log("t1", &fields(serde_json::json!({ "max_sessions": 3 }))).unwrap();
        sync_all(&mini, &book, &air);
        for m in [&mini, &book, &air] {
            let a = on_log(m, "t1").unwrap().access;
            assert_eq!((a.connectors.as_slice(), a.max_sessions, a.spend_per_day), (["linear".to_string()].as_slice(), Some(3), Some(12.5)));
        }
        mini.move_home("t1", "book", 2).unwrap();
        assert_eq!(home_of(&mini, "t1"), (Some("book".into()), 3), "the number only goes up");
    }

    /// X127: only the central host moves a home, from the number the user
    /// saw: a stale number is refused as such. A move names a member Mac,
    /// never a worker with no log, and only of a synced team.
    #[tokio::test]
    async fn a_move_is_refused_off_the_central_host_from_a_stale_number_or_to_a_worker_with_no_log() {
        let (_homes, mini, book, air) = moved_account().await;
        assert_eq!(book.move_home("t1", "air", 1).unwrap_err().to_string(), "only the central host moves a teammate's home");
        assert_eq!(mini.move_home("t1", "air", 0).unwrap_err().to_string(), "Mira is already given to book", "asked for before it had one");
        let stale = mini.move_home("t1", "air", 2).unwrap_err();
        assert!(stale.is::<crate::team::StaleHome>(), "{stale}");
        assert_eq!(stale.to_string(), "Mira's home moved meanwhile");
        assert_eq!(mini.move_home("t1", "cloud-1", 1).unwrap_err().to_string(), "cloud-1 is not a Mac of this account");
        mini.set_team_sync("ws", false).unwrap();
        assert_eq!(mini.move_home("t1", "air", 1).unwrap_err().to_string(), "Mira's team is not synced, so it runs on the host that has it");
        sync_all(&mini, &book, &air);
        for m in [&mini, &book, &air] {
            assert_eq!(home_of(m, "t1"), (Some("book".into()), 1));
        }
    }

    /// X127: the central host linked anew, to a central host that has not
    /// answered yet, is no central host: it confirms no teammate's first
    /// home and moves none. Made the central host again, it finds no home
    /// from the time between.
    #[tokio::test]
    async fn a_central_host_linked_anew_confirms_and_moves_no_home_and_none_from_then_counts_once_it_is_central_again() {
        let (_homes, mini, book, air) = moved_account().await;
        linked_anew(&mini);
        hired_by_hand(&book, now_ms(), "t2", "ws", "Noa");
        sync(&book, &mini);
        assert_eq!(home_of(&mini, "t2"), (None, 0), "no claim confirmed");
        let e = mini.move_home("t1", "air", 1).unwrap_err();
        assert_eq!(e.to_string(), "only the central host moves a teammate's home");
        // The user makes the mini the central host again, as `link.set` does.
        mini.set_central_here(true);
        mini.set_central_account(None);
        mini.referee_permissions(None);
        assert_eq!(home_of(&mini, "t1"), (Some("book".into()), 1));
        assert_eq!(home_of(&mini, "t2"), (None, 0));
        sync(&mini, &book);
        sync(&mini, &air);
        for m in [&book, &air] {
            assert_eq!(home_of(m, "t1"), (Some("book".into()), 1));
        }
    }

    /// X127: an access refusal names each host by the name the account
    /// knows for it, as a teammate's home is shown, and by its worker id
    /// while the account knows no name for it.
    #[tokio::test]
    async fn an_access_refusal_names_the_home_and_the_central_host_by_their_names() {
        let (_homes, mini, book, air) = moved_account().await;
        book.name_member("Alex's MacBook Pro");
        sync_all(&mini, &book, &air);
        let spend = fields(serde_json::json!({ "spend_per_day": 99.0 }));
        let e = air.update_teammate_on_log("t1", &spend).unwrap_err();
        assert_eq!(e.to_string(), "only Alex's MacBook Pro, Mira's home, or the central host mini changes its spend_per_day");
        mini.name_member("studio-mini");
        sync_all(&mini, &book, &air);
        let e = air.update_teammate_on_log("t1", &spend).unwrap_err();
        assert_eq!(e.to_string(), "only Alex's MacBook Pro, Mira's home, or the central host studio-mini changes its spend_per_day");
    }

    /// X127: the central host linked anew, to a central host that has not
    /// answered yet, is no central host: it changes no access of a
    /// teammate homed elsewhere, while the teammate's home still does.
    /// Made the central host again, it does.
    #[tokio::test]
    async fn a_central_host_linked_anew_changes_no_access_of_a_teammate_homed_elsewhere_until_it_is_central_again() {
        let (_homes, mini, book, air) = moved_account().await;
        linked_anew(&mini);
        let e = mini.update_teammate_on_log("t1", &fields(serde_json::json!({ "spend_per_day": 99.0 }))).unwrap_err();
        assert_eq!(e.to_string(), "only book, Mira's home, or the central host mini changes its spend_per_day");
        book.update_teammate_on_log("t1", &fields(serde_json::json!({ "spend_per_day": 20.0 }))).unwrap();
        // The user makes the mini the central host again, as `link.set` does.
        mini.set_central_here(true);
        mini.set_central_account(None);
        mini.referee_permissions(None);
        sync(&book, &mini);
        mini.update_teammate_on_log("t1", &fields(serde_json::json!({ "spend_per_day": 30.0 }))).unwrap();
        sync_all(&mini, &book, &air);
        for m in [&mini, &book, &air] {
            assert_eq!(on_log(m, "t1").unwrap().access.spend_per_day, Some(30.0));
        }
    }

    /// X127, X55: a member linked anew, while its new central host has not
    /// answered, keeps the central host before for every kind that counts
    /// from it alone: only it or the teammate's home changes the teammate's
    /// access, it is the central host of the synced folders, and the
    /// archive fields the member asked of it still wait.
    #[tokio::test]
    async fn a_member_linked_anew_keeps_the_central_host_before_for_access_folders_and_archive_asks() {
        let (_homes, _mini, _book, air) = moved_account().await;
        air.set_git_account(&git_fields(serde_json::json!({ "archive_branch": "always" }))).unwrap();
        linked_anew(&air);
        let e = air.update_teammate_on_log("t1", &fields(serde_json::json!({ "spend_per_day": 99.0 }))).unwrap_err();
        assert_eq!(e.to_string(), "only book, Mira's home, or the central host mini changes its spend_per_day");
        assert_eq!(air.folder_authors().central, "mini");
        assert_eq!(serde_json::to_value(air.git_asked()).unwrap(), serde_json::json!({ "archive_branch": "always" }));
    }

    /// X127: a claim the central host held before the teammate's hire
    /// reached it proves nothing: with the hiring host's claim it is two
    /// claims, and confirms neither. A claim from a member that never
    /// wrote the teammate's hire is no claim at all.
    #[tokio::test]
    async fn a_claim_held_before_the_hire_reached_the_central_host_proves_nothing() {
        let (_homes, mini, book, air) = refereed_account().await;
        let t = now_ms();
        put(&air, t, "teammate", "t1", "hired_at", serde_json::json!(t));
        put(&air, t, "teammate_access", "t1", "home", serde_json::json!("air"));
        sync(&air, &mini);
        hired_by_hand(&book, t + 1, "t1", "ws", "Mira");
        sync_all(&mini, &book, &air);
        assert_eq!(on_log(&mini, "t1").unwrap().home, None);
        hired_by_hand(&book, t + 2, "t2", "ws", "Noa");
        sync_all(&mini, &book, &air);
        put(&air, t + 3, "teammate_access", "t2", "home", serde_json::json!("air"));
        sync_all(&mini, &book, &air);
        assert_eq!(on_log(&mini, "t2").unwrap().claims, ["book"]);
    }

    /// X127: a home names a member, a worker that owns a log in the
    /// account. A cloud machine never does, so a home naming a worker
    /// with no log never counts, not even from the central host.
    #[tokio::test]
    async fn a_home_naming_a_worker_with_no_log_in_the_account_never_counts() {
        let (_homes, mini, book, air) = refereed_account().await;
        let t = now_ms();
        hired_by_hand(&book, t, "t1", "ws", "Mira");
        sync_all(&mini, &book, &air);
        put(&mini, t + 1, "teammate_home", "t1", "host", serde_json::json!("cloud-1"));
        put(&mini, t + 1, "teammate_home", "t1", "epoch", serde_json::json!(2));
        sync_all(&mini, &book, &air);
        for m in [&mini, &book, &air] {
            assert_eq!(on_log(m, "t1").unwrap().home.as_deref(), Some("book"));
        }
    }

    /// Kevin's rule: a teammate's spend limit written by a member that is
    /// not its home counts on no Mac, that member's included; written by
    /// its home, or by the central host, it counts everywhere.
    #[tokio::test]
    async fn a_spend_limit_from_a_member_that_is_not_the_home_counts_on_no_mac_not_even_its_own() {
        let (_homes, mini, book, air) = refereed_account().await;
        let t = now_ms();
        hired_by_hand(&book, t, "t1", "ws", "Mira");
        put(&air, t + 1, "teammate_access", "t1", "spend_per_day", serde_json::json!(500.0));
        sync_all(&mini, &book, &air);
        for m in [&mini, &book, &air] {
            assert_eq!(on_log(m, "t1").unwrap().access.spend_per_day, Some(20.0));
        }
        put(&book, t + 2, "teammate_access", "t1", "spend_per_day", serde_json::json!(35.0));
        sync_all(&mini, &book, &air);
        for m in [&mini, &book, &air] {
            assert_eq!(on_log(m, "t1").unwrap().access.spend_per_day, Some(35.0));
        }
        put(&mini, t + 3, "teammate_access", "t1", "spend_per_day", serde_json::json!(10.0));
        sync_all(&mini, &book, &air);
        for m in [&mini, &book, &air] {
            assert_eq!(on_log(m, "t1").unwrap().access.spend_per_day, Some(10.0));
        }
    }

    /// Before the central host writes its referee record, no home is
    /// confirmed, so no host's access change counts, not from every member
    /// as older permissions did, and not from the host that hired it. As
    /// it starts to referee, the central host confirms that host's claim,
    /// and from then on its access changes count.
    #[tokio::test]
    async fn before_the_central_host_referees_no_home_is_confirmed_so_no_hosts_access_change_counts() {
        let (_a, mini) = member("mini").await;
        let (_b, book) = member("book").await;
        let (_c, air) = member("air").await;
        book.set_central_account(Some("mini".into()));
        air.set_central_account(Some("mini".into()));
        let t = now_ms();
        hired_by_hand(&book, t, "t1", "ws", "Mira");
        put(&book, t + 1, "teammate_access", "t1", "max_sessions", serde_json::json!(7));
        put(&air, t + 2, "teammate_access", "t1", "spend_per_day", serde_json::json!(500.0));
        put(&air, t + 2, "teammate_access", "t1", "edits_team", serde_json::json!(true));
        sync_all(&mini, &book, &air);
        for m in [&mini, &book, &air] {
            let t = on_log(m, "t1").unwrap();
            assert_eq!((t.home, t.access.max_sessions, t.access.spend_per_day, t.access.edits_team), (None, Some(4), Some(20.0), false));
        }
        mini.set_central_here(true);
        mini.referee_permissions(None);
        sync_all(&mini, &book, &air);
        for m in [&mini, &book, &air] {
            let t = on_log(m, "t1").unwrap();
            assert_eq!((t.home.as_deref(), t.home_epoch, t.access.max_sessions, t.access.spend_per_day, t.access.edits_team), (Some("book"), 1, Some(7), Some(20.0), false));
        }
    }

    /// The central host, as it starts to referee, makes no member's access
    /// change its own: one a member that is not the home wrote before
    /// counts nowhere after either.
    #[tokio::test]
    async fn an_access_change_a_member_made_before_the_referee_counts_nowhere_after_it() {
        let (_a, mini) = member("mini").await;
        let (_b, book) = member("book").await;
        let (_c, air) = member("air").await;
        book.set_central_account(Some("mini".into()));
        air.set_central_account(Some("mini".into()));
        let t = now_ms();
        hired_by_hand(&book, t, "t1", "ws", "Mira");
        put(&air, t + 1, "teammate_access", "t1", "spend_per_day", serde_json::json!(500.0));
        sync_all(&mini, &book, &air);
        mini.set_central_here(true);
        mini.referee_permissions(None);
        sync_all(&mini, &book, &air);
        assert!(mini.permissions_refereed());
        for m in [&mini, &book, &air] {
            assert_eq!(on_log(m, "t1").unwrap().access.spend_per_day, Some(20.0));
        }
    }

    /// X127, X132: a value that does not fit the team's rules reads as
    /// never set. A routine with a 4,001-character text or a bad `when` is
    /// not listed; a teammate with a blank name is not listed; a
    /// `max_sessions` past 50 is the hire's.
    #[tokio::test]
    async fn a_team_value_that_does_not_fit_reads_as_never_set() {
        let (_homes, mini, book, air) = refereed_account().await;
        let t = now_ms();
        hired_by_hand(&book, t, "t1", "ws", "Mira");
        hired_by_hand(&book, t, "t2", "ws", "   ");
        put(&book, t + 1, "teammate_access", "t1", "max_sessions", serde_json::json!(9));
        put(&book, t + 2, "teammate_access", "t1", "max_sessions", serde_json::json!(51));
        let routine = |m: &SessionManager, ms: u64, id: &str, at: &str, text: &str| {
            put(m, ms, "routine", id, "teammate", serde_json::json!("t1"));
            put(m, ms, "routine", id, "name", serde_json::json!("Standup"));
            put(m, ms, "routine", id, "when", serde_json::json!({ "kind": "schedule", "at": at }));
            put(m, ms, "routine", id, "text", serde_json::json!(text));
        };
        routine(&air, t + 1, "r1", "9:00", "Post the board");
        put(&air, t + 2, "routine", "r1", "text", serde_json::json!("x".repeat(4001)));
        routine(&air, t + 1, "r2", "25:00", "Post the board");
        routine(&air, t + 1, "r3", "9:00", &"x".repeat(4000));
        sync_all(&mini, &book, &air);
        for m in [&mini, &book, &air] {
            let team = m.team_on_log();
            assert_eq!(team.teammates.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), ["t1"]);
            let t1 = &team.teammates[0];
            assert_eq!(t1.access.max_sessions, Some(4));
            assert_eq!(t1.routines.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), ["r3"]);
        }
    }

    /// X127: a teammate or routine id from the account names a folder on
    /// every host, so one that is not `[a-z0-9][a-z0-9-]{0,63}` is not
    /// listed: `..` and an id with a `/` written into a member's log are
    /// left out on every host, with what they hold.
    #[tokio::test]
    async fn a_teammate_or_routine_id_that_could_name_another_folder_is_not_listed() {
        let (_homes, mini, book, air) = refereed_account().await;
        let t = now_ms();
        hired_by_hand(&book, t, "t1", "ws", "Mira");
        hired_by_hand(&air, t, "..", "ws", "Dot");
        hired_by_hand(&air, t, "a/b", "ws", "Slash");
        hired_by_hand(&air, t, "Upper", "ws", "Upper");
        let routine = |m: &SessionManager, id: &str| {
            put(m, t + 1, "routine", id, "teammate", serde_json::json!("t1"));
            put(m, t + 1, "routine", id, "name", serde_json::json!("Standup"));
            put(m, t + 1, "routine", id, "when", serde_json::json!({ "kind": "schedule", "at": "9:00" }));
            put(m, t + 1, "routine", id, "text", serde_json::json!("Post the board"));
        };
        routine(&book, "r1");
        routine(&air, "..");
        routine(&air, "r/1");
        sync_all(&mini, &book, &air);
        for m in [&mini, &book, &air] {
            let team = m.team_on_log();
            assert_eq!(team.teammates.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), ["t1"]);
            assert_eq!(team.teammates[0].routines.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), ["r1"]);
        }
    }

    /// Fields as the app sends them.
    fn fields(v: serde_json::Value) -> serde_json::Map<String, serde_json::Value> {
        v.as_object().unwrap().clone()
    }

    /// Hires teammate `id` called `name` in workspace `ws` on `m`, with
    /// what it may reach and spend `access`.
    fn hire(m: &SessionManager, id: &str, ws: &str, name: &str, access: serde_json::Value) {
        m.hire_on_log(id, &fields(serde_json::json!({ "workspace": ws, "name": name, "role": "Reviewer" })), &fields(access)).unwrap();
    }

    /// X127: a teammate hired on one Mac is listed on every Mac with its
    /// fields, its home and not paused.
    #[tokio::test]
    async fn a_teammate_hired_on_one_mac_is_listed_on_every_mac_with_its_home() {
        let (_homes, mini, book, air) = refereed_account().await;
        let teammate = fields(serde_json::json!({
            "workspace": "ws", "name": " Mira ", "role": "Staff reviewer", "instructions": "Keep the board tidy.",
            "color": "blue", "model": "opus", "effort": "high",
        }));
        let access = fields(serde_json::json!({
            "mode": "acceptEdits", "chat_mode": "auto", "projects": ["git.invalid/acme/shop|4171b03c"],
            "connectors": ["linear"], "board_changes": true, "max_sessions": 2, "spend_per_day": 12.5,
        }));
        book.hire_on_log("t1", &teammate, &access).unwrap();
        sync_all(&mini, &book, &air);
        for m in [&mini, &book, &air] {
            let t = on_log(m, "t1").unwrap();
            assert_eq!(
                (t.workspace.as_str(), t.name.as_str(), t.role.as_str(), t.instructions.as_str()),
                ("ws", "Mira", "Staff reviewer", "Keep the board tidy.")
            );
            assert_eq!(t.color, moonlet_proto::types::WorkspaceColor::Blue);
            assert_eq!((t.model.as_deref(), t.effort.as_deref()), (Some("opus"), Some("high")));
            assert_eq!(t.home.as_deref(), Some("book"));
            assert!(!t.paused);
            assert!(t.hired_at > 0);
            assert_eq!(t.reports_to, None);
            let a = t.access;
            assert_eq!((a.mode.as_deref(), a.chat_mode.as_deref()), (Some("acceptEdits"), Some("auto")));
            assert_eq!(a.projects, ["git.invalid/acme/shop|4171b03c"]);
            assert!(!a.all_projects);
            assert_eq!(a.connectors, ["linear"]);
            assert!(a.board_changes && !a.approves_sessions && !a.edits_team);
            assert_eq!((a.max_sessions, a.spend_per_day), (Some(2), Some(12.5)));
        }
        // A hire without limits or projects gets the hire's: 4 sessions,
        // $20 a day, every project, once the central host confirmed its
        // home.
        hire(&air, "t2", "ws", "Noa", serde_json::json!({}));
        sync_all(&mini, &book, &air);
        let a = on_log(&air, "t2").unwrap().access;
        assert_eq!((a.max_sessions, a.spend_per_day, a.all_projects), (Some(4), Some(20.0), true));
        assert!(book.hire_on_log("t1", &teammate, &access).is_err(), "an id is hired once");
    }

    /// X127: two fields of a teammate changed on two Macs are both kept;
    /// of one field changed on two Macs, the later stamp wins.
    #[tokio::test]
    async fn two_fields_changed_on_two_macs_are_both_kept_and_of_one_field_the_later_wins() {
        let (_homes, mini, book, air) = refereed_account().await;
        hire(&book, "t1", "ws", "Mira", serde_json::json!({}));
        sync_all(&mini, &book, &air);
        air.update_teammate_on_log("t1", &fields(serde_json::json!({ "instructions": "Review every PR." }))).unwrap();
        book.update_teammate_on_log("t1", &fields(serde_json::json!({ "color": "violet" }))).unwrap();
        sync_all(&mini, &book, &air);
        for m in [&mini, &book, &air] {
            let t = on_log(m, "t1").unwrap();
            assert_eq!((t.instructions.as_str(), t.color), ("Review every PR.", moonlet_proto::types::WorkspaceColor::Violet));
        }
        let t = now_ms() + 1_000;
        put(&book, t + 10, "teammate", "t1", "role", serde_json::json!("Lead"));
        put(&air, t + 5, "teammate", "t1", "role", serde_json::json!("Tester"));
        sync_all(&mini, &book, &air);
        for m in [&mini, &book, &air] {
            assert_eq!(on_log(m, "t1").unwrap().role, "Lead");
        }
    }

    /// X127: a teammate's workspace is fixed at its hire: the setter
    /// refuses a change, and a later change on the log is ignored.
    #[tokio::test]
    async fn a_teammates_workspace_is_fixed_at_its_hire() {
        let (_homes, mini, book, air) = refereed_account().await;
        hire(&book, "t1", "ws", "Mira", serde_json::json!({}));
        sync_all(&mini, &book, &air);
        let e = air.update_teammate_on_log("t1", &fields(serde_json::json!({ "workspace": "other" }))).unwrap_err();
        assert_eq!(e.to_string(), "a teammate's workspace is fixed at its hire");
        put(&air, now_ms() + 1_000, "teammate", "t1", "workspace", serde_json::json!("other"));
        sync_all(&mini, &book, &air);
        for m in [&mini, &book, &air] {
            assert_eq!(on_log(m, "t1").unwrap().workspace, "ws");
        }
    }

    /// X127: a teammate's workspace is its host's own until the central host
    /// confirms its home, and the central host's record from then on: an
    /// older change from another member changes nothing on any host, after
    /// a move too.
    #[tokio::test]
    async fn a_teammates_workspace_is_the_one_confirmed_with_its_home() {
        let (_homes, mini, book, air) = refereed_account().await;
        let t = now_ms();
        put(&air, t - 9_000, "teammate", "t1", "workspace", serde_json::json!("other"));
        hired_by_hand(&book, t, "t1", "ws", "Mira");
        sync(&air, &book);
        let waiting = on_log(&book, "t1").unwrap();
        assert_eq!((waiting.workspace.as_str(), waiting.home), ("ws", None), "not confirmed yet");
        sync_all(&mini, &book, &air);
        mini.set_team_sync("ws", true).unwrap();
        for moved in [false, true] {
            if moved {
                mini.move_home("t1", "air", 1).unwrap();
            }
            for (m, ms) in [(&air, t - 8_000), (&book, t - 7_000)] {
                put(m, ms, "teammate", "t1", "workspace", serde_json::json!("other"));
            }
            sync_all(&mini, &book, &air);
            for m in [&mini, &book, &air] {
                let on = on_log(m, "t1").unwrap();
                assert_eq!((on.workspace.as_str(), on.home.as_deref()), ("ws", Some(if moved { "air" } else { "book" })));
            }
        }
    }

    /// X127: the same once the user chose the home of a teammate two hosts
    /// claimed.
    #[tokio::test]
    async fn a_home_chosen_among_two_claims_fixes_the_teammates_workspace_too() {
        let (_homes, mini, book, air) = refereed_account().await;
        let t = now_ms();
        hired_by_hand(&book, t, "t1", "ws", "Mira");
        put(&air, t + 1, "teammate", "t1", "hired_at", serde_json::json!(t + 1));
        put(&air, t + 1, "teammate_access", "t1", "home", serde_json::json!("air"));
        let mut both = book.own_changes_for(&mini);
        both.extend(air.own_changes_for(&mini));
        mini.apply_account(both);
        mini.set_team_sync("ws", true).unwrap();
        mini.move_home("t1", "book", 0).unwrap();
        sync_all(&mini, &book, &air);
        put(&air, t - 8_000, "teammate", "t1", "workspace", serde_json::json!("other"));
        sync_all(&mini, &book, &air);
        for m in [&mini, &book, &air] {
            let on = on_log(m, "t1").unwrap();
            assert_eq!((on.workspace.as_str(), on.home.as_deref()), ("ws", Some("book")));
        }
    }

    /// X127: an access field set on a Mac that is neither the teammate's
    /// home nor the central host is refused, naming who can set it; the
    /// home and the central host set it.
    #[tokio::test]
    async fn a_teammates_access_is_set_only_on_its_home_or_the_central_host() {
        let (_homes, mini, book, air) = refereed_account().await;
        hire(&book, "t1", "ws", "Mira", serde_json::json!({}));
        sync_all(&mini, &book, &air);
        let e = air.update_teammate_on_log("t1", &fields(serde_json::json!({ "spend_per_day": 500 }))).unwrap_err();
        assert_eq!(e.to_string(), "only book, Mira's home, or the central host mini changes its spend_per_day");
        book.update_teammate_on_log("t1", &fields(serde_json::json!({ "spend_per_day": 35 }))).unwrap();
        mini.update_teammate_on_log("t1", &fields(serde_json::json!({ "edits_team": true }))).unwrap();
        sync_all(&mini, &book, &air);
        for m in [&mini, &book, &air] {
            let a = on_log(m, "t1").unwrap().access;
            assert_eq!((a.spend_per_day, a.edits_team), (Some(35.0), true));
        }
        // A value that does not fit is refused, and nothing of the change is set.
        let e = book.update_teammate_on_log("t1", &fields(serde_json::json!({ "role": "Lead", "max_sessions": 51 }))).unwrap_err();
        assert_eq!(e.to_string(), "51 cannot be a teammate's max_sessions");
        assert_eq!(on_log(&book, "t1").unwrap().role, "Reviewer");
    }

    /// X127: any member pauses a teammate. Un-pausing turns its spending
    /// back on, so it counts only from its home and the central host.
    #[tokio::test]
    async fn any_member_pauses_a_teammate_and_only_its_home_or_the_central_host_resumes_it() {
        let (_homes, mini, book, air) = refereed_account().await;
        hire(&book, "t1", "ws", "Mira", serde_json::json!({}));
        sync_all(&mini, &book, &air);
        air.pause_on_log("t1").unwrap();
        sync_all(&mini, &book, &air);
        assert!(on_log(&mini, "t1").unwrap().paused);
        assert!(air.resume_on_log("t1").is_err());
        put(&air, now_ms() + 1_000, "teammate_access", "t1", "resumed_at", serde_json::json!(now_ms() + 1_000));
        sync_all(&mini, &book, &air);
        for m in [&mini, &book, &air] {
            assert!(on_log(m, "t1").unwrap().paused);
        }
        book.resume_on_log("t1").unwrap();
        sync_all(&mini, &book, &air);
        for m in [&mini, &book, &air] {
            assert!(!on_log(m, "t1").unwrap().paused);
        }
    }

    /// X127: a teammate let go on one Mac is gone on every Mac, though
    /// another edited it later; its access and routines are not listed.
    #[tokio::test]
    async fn a_teammate_let_go_on_one_mac_is_gone_everywhere_with_its_access_and_routines() {
        let (_homes, mini, book, air) = refereed_account().await;
        hire(&book, "t1", "ws", "Mira", serde_json::json!({}));
        let r = super::new_routine_id();
        book.set_routine_on_log(&r, &fields(serde_json::json!({ "teammate": "t1", "name": "Standup", "on": true, "when": { "kind": "schedule", "at": "9:00" }, "text": "Post the board" }))).unwrap();
        sync_all(&mini, &book, &air);
        air.let_go_on_log("t1").unwrap();
        book.update_teammate_on_log("t1", &fields(serde_json::json!({ "instructions": "Later." }))).unwrap();
        put(&book, now_ms() + 1_000, "teammate_access", "t1", "spend_per_day", serde_json::json!(5));
        sync_all(&mini, &book, &air);
        for m in [&mini, &book, &air] {
            assert_eq!(m.team_on_log(), super::TeamOnLog::default());
        }
        assert!(book.update_teammate_on_log("t1", &fields(serde_json::json!({ "role": "Lead" }))).is_err());
    }

    /// A routine as the app sends it in a teammate's list: an empty id for
    /// a new one.
    fn app_routine(id: &str, name: &str, at: &str, text: &str) -> moonlet_proto::types::Routine {
        moonlet_proto::types::Routine {
            id: id.into(),
            name: name.into(),
            on: true,
            when: moonlet_proto::types::RoutineWhen::Schedule { at: at.into() },
            text: text.into(),
            working_days: false,
            since: 0,
            last_ran: None,
        }
    }

    /// What member `m` wrote to record `id` after its change number
    /// `after`: each change's field, or `deleted`.
    fn written_since(m: &SessionManager, after: u64, id: &str) -> Vec<String> {
        let (name, _) = m.own_log().unwrap();
        let all: Vec<Change> = m.account_changes_for(&Default::default());
        all.into_iter()
            .filter(|c| c.stamp.member == name && c.seq > after && c.id == id)
            .map(|c| match c.op {
                moonlet_proto::types::ChangeOp::Set { field, .. } => field,
                moonlet_proto::types::ChangeOp::Delete => "deleted".into(),
            })
            .collect()
    }

    /// X132, X127: a teammate's routines, sent whole as the app sends them,
    /// go on the log as a diff: a new routine gets an id of its own, a
    /// changed one gets only the fields that changed, and one left out is
    /// deleted on every Mac.
    #[tokio::test]
    async fn a_routine_list_goes_on_the_log_as_new_changed_and_deleted_routines() {
        let (_homes, mini, book, air) = refereed_account().await;
        hire(&book, "t1", "ws", "Mira", serde_json::json!({}));
        let none = fields(serde_json::json!({}));
        let list = vec![app_routine("", "Standup", "9:00", "Post the board"), app_routine("", "Retro", "16:00", "Run the retro")];
        book.update_on_log("t1", &none, None, Some(super::RoutinesEdit::Whole(list))).unwrap();
        sync_all(&mini, &book, &air);
        let made = on_log(&air, "t1").unwrap().routines;
        let ids: Vec<&str> = made.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(ids.len(), 2);
        assert!(ids.iter().all(|id| id.len() == 12) && ids[0] != ids[1], "{ids:?}");
        let (standup, retro) = (made[0].id.clone(), made[1].id.clone());

        let before = air.own_log().unwrap().1;
        let list = vec![app_routine(&standup, "Standup", "9:00", "Post the board in #eng"), app_routine("", "Demo", "15:00", "Demo the week")];
        air.update_on_log("t1", &none, None, Some(super::RoutinesEdit::Whole(list))).unwrap();
        assert_eq!(written_since(&air, before, &standup), ["text"]);
        assert_eq!(written_since(&air, before, &retro), ["deleted"]);
        sync_all(&mini, &book, &air);
        for m in [&mini, &book, &air] {
            let t1 = on_log(m, "t1").unwrap();
            let got: Vec<(&str, &str)> = t1.routines.iter().map(|r| (r.name.as_str(), r.text.as_str())).collect();
            assert_eq!(got, [("Standup", "Post the board in #eng"), ("Demo", "Demo the week")]);
            assert_eq!((t1.routines[0].id.as_str(), t1.routines[0].since), (standup.as_str(), made[0].since), "a new text keeps its since");
            assert!(m.with_log(|log| log.is_deleted(super::ROUTINE, &retro)));
        }
    }

    /// X127: one routine added, changed or deleted by its id goes on the
    /// log against the routines the log holds then, so a routine another
    /// Mac made meanwhile is kept, and a change of one deleted meanwhile is
    /// refused rather than made again.
    #[tokio::test]
    async fn one_routine_changed_by_its_id_keeps_the_routines_another_mac_made() {
        let (_homes, mini, book, air) = refereed_account().await;
        hire(&book, "t1", "ws", "Mira", serde_json::json!({}));
        let none = fields(serde_json::json!({}));
        let one = |set: Option<moonlet_proto::types::Routine>, delete: Option<&str>| Some(super::RoutinesEdit::One { set, delete: delete.map(String::from) });
        book.update_on_log("t1", &none, None, one(Some(app_routine("", "Standup", "9:00", "Post the board")), None)).unwrap();
        sync_all(&mini, &book, &air);
        let standup = on_log(&air, "t1").unwrap().routines[0].id.clone();
        air.update_on_log("t1", &none, None, one(Some(app_routine("", "Retro", "16:00", "Run the retro")), None)).unwrap();
        sync_all(&mini, &book, &air);
        book.update_on_log("t1", &none, None, one(Some(app_routine(&standup, "Standup", "9:00", "Post the board in #eng")), None)).unwrap();
        sync_all(&mini, &book, &air);
        for m in [&mini, &book, &air] {
            let got: Vec<(String, String)> = on_log(m, "t1").unwrap().routines.iter().map(|r| (r.name.clone(), r.text.clone())).collect();
            assert_eq!(got, [("Standup".to_string(), "Post the board in #eng".to_string()), ("Retro".to_string(), "Run the retro".to_string())]);
        }
        air.update_on_log("t1", &none, None, one(None, Some(&standup))).unwrap();
        sync_all(&mini, &book, &air);
        let names: Vec<String> = on_log(&book, "t1").unwrap().routines.iter().map(|r| r.name.clone()).collect();
        assert_eq!(names, ["Retro"]);
        let e = book.update_on_log("t1", &none, None, one(Some(app_routine(&standup, "Standup", "10:00", "Post the board")), None)).unwrap_err();
        assert_eq!(e.to_string(), "that routine is no longer there");
    }

    /// X127: a change of fields, a pause and routines goes on the log in one
    /// batch, so one refused part writes none of it.
    #[tokio::test]
    async fn a_refused_part_of_a_teammates_change_writes_none_of_it() {
        let (_homes, mini, book, air) = refereed_account().await;
        hire(&book, "t1", "ws", "Mira", serde_json::json!({}));
        sync_all(&mini, &book, &air);
        let before = air.own_log().unwrap().1;
        let routines = Some(super::RoutinesEdit::Whole(vec![app_routine("", "Standup", "9:00", "Post the board")]));
        let e = air.update_on_log("t1", &fields(serde_json::json!({ "role": "Lead", "spend_per_day": 5 })), Some(true), routines).unwrap_err();
        assert_eq!(e.to_string(), "only book, Mira's home, or the central host mini changes its spend_per_day");
        assert_eq!(air.own_log().unwrap().1, before);
        let e = air.update_on_log("t1", &fields(serde_json::json!({})), Some(false), None).unwrap_err();
        assert_eq!(e.to_string(), "only book, Mira's home, or the central host mini changes its resumed_at");
        air.update_on_log("t1", &fields(serde_json::json!({ "role": "Lead" })), Some(true), None).unwrap();
        sync_all(&mini, &book, &air);
        let t1 = on_log(&mini, "t1").unwrap();
        assert_eq!((t1.role.as_str(), t1.paused, t1.routines.len()), ("Lead", true, 0));
    }

    /// X132: two routines of one teammate edited on two Macs are both
    /// kept; a routine's teammate is fixed when it is made; a 21st
    /// routine is cut and marked.
    #[tokio::test]
    async fn routines_are_records_of_their_own_fixed_to_their_teammate_and_twenty_at_most() {
        let (_homes, mini, book, air) = refereed_account().await;
        hire(&book, "t1", "ws", "Mira", serde_json::json!({}));
        hire(&book, "t2", "ws", "Noa", serde_json::json!({}));
        let routine = |name: &str| fields(serde_json::json!({ "teammate": "t1", "name": name, "on": true, "when": { "kind": "schedule", "at": "9:00" }, "text": "Post the board" }));
        let (r1, r2) = (super::new_routine_id(), super::new_routine_id());
        book.set_routine_on_log(&r1, &routine("Standup")).unwrap();
        book.set_routine_on_log(&r2, &routine("Retro")).unwrap();
        sync_all(&mini, &book, &air);
        air.set_routine_on_log(&r1, &fields(serde_json::json!({ "text": "Post the board in #eng" }))).unwrap();
        book.set_routine_on_log(&r2, &fields(serde_json::json!({ "when": { "kind": "schedule", "at": "16:30" } }))).unwrap();
        let e = air.set_routine_on_log(&r2, &fields(serde_json::json!({ "teammate": "t2" }))).unwrap_err();
        assert_eq!(e.to_string(), "a routine stays with the teammate it was made for");
        put(&air, now_ms() + 1_000, "routine", &r2, "teammate", serde_json::json!("t2"));
        sync_all(&mini, &book, &air);
        for m in [&mini, &book, &air] {
            let t1 = on_log(m, "t1").unwrap();
            let got: Vec<(&str, &str)> = t1.routines.iter().map(|r| (r.name.as_str(), r.text.as_str())).collect();
            assert_eq!(got, [("Standup", "Post the board in #eng"), ("Retro", "Post the board")]);
            assert_eq!(t1.routines[1].when, moonlet_proto::types::RoutineWhen::Schedule { at: "16:30".into() });
            assert!(on_log(m, "t2").unwrap().routines.is_empty());
        }
        for n in 3..=20 {
            book.set_routine_on_log(&super::new_routine_id(), &routine(&format!("Routine {n}"))).unwrap();
        }
        let e = book.set_routine_on_log(&super::new_routine_id(), &routine("Routine 21")).unwrap_err();
        assert_eq!(e.to_string(), "a teammate has 20 routines at most");
        // One more, made on another Mac while apart.
        let late = super::new_routine_id();
        for (f, v) in [("teammate", serde_json::json!("t1")), ("name", serde_json::json!("Routine 21")), ("when", serde_json::json!({ "kind": "schedule", "at": "9:00" })), ("text", serde_json::json!("x"))] {
            put(&air, now_ms() + 2_000, "routine", &late, f, v);
        }
        sync_all(&mini, &book, &air);
        for m in [&mini, &book, &air] {
            let team = m.team_on_log();
            assert_eq!(team.routines_cut, ["t1"]);
            let t1 = team.teammates.iter().find(|t| t.id == "t1").unwrap();
            assert_eq!(t1.routines.len(), 20);
            assert!(t1.routines.iter().all(|r| r.id != late));
        }
        book.delete_routine_on_log(&r1).unwrap();
        sync_all(&mini, &book, &air);
        assert!(on_log(&air, "t1").unwrap().routines.iter().all(|r| r.id != r1));
    }

    /// X127: two teammates named "Noa" and "noa" in one workspace, hired
    /// on two Macs while apart, are both listed, and marked as a pair.
    #[tokio::test]
    async fn two_teammates_with_one_name_in_a_workspace_are_both_listed_and_marked() {
        let (_homes, mini, book, air) = refereed_account().await;
        hire(&book, "t1", "ws", "Noa", serde_json::json!({}));
        hire(&air, "t2", "ws", "noa", serde_json::json!({}));
        hire(&air, "t3", "other", "Noa", serde_json::json!({}));
        sync_all(&mini, &book, &air);
        for m in [&mini, &book, &air] {
            let team = m.team_on_log();
            assert_eq!(team.teammates.len(), 3);
            assert_eq!(team.same_name, [("t1".to_string(), "t2".to_string())]);
        }
    }

    /// X127: a teammate reporting to one let go on another Mac reports to
    /// the user.
    #[tokio::test]
    async fn a_manager_that_was_let_go_reads_as_the_user() {
        let (_homes, mini, book, air) = refereed_account().await;
        hire(&book, "boss", "ws", "Mira", serde_json::json!({}));
        hire(&book, "t1", "ws", "Noa", serde_json::json!({}));
        book.update_teammate_on_log("t1", &fields(serde_json::json!({ "reports_to": "boss" }))).unwrap();
        sync_all(&mini, &book, &air);
        assert_eq!(on_log(&air, "t1").unwrap().reports_to.as_deref(), Some("boss"));
        air.let_go_on_log("boss").unwrap();
        sync_all(&mini, &book, &air);
        for m in [&mini, &book, &air] {
            assert_eq!(on_log(m, "t1").unwrap().reports_to, None);
        }
    }

    /// X127: whom a teammate reports to only shows on the team: it lets
    /// its manager answer, approve or send nothing for it. So it is a
    /// plain field, and a member that is neither the home nor the central
    /// host sets it for every Mac.
    #[tokio::test]
    async fn a_teammates_manager_is_a_plain_field_every_members_change_counts_for() {
        let (_homes, mini, book, air) = refereed_account().await;
        hire(&book, "boss", "ws", "Mira", serde_json::json!({}));
        hire(&book, "t1", "ws", "Noa", serde_json::json!({}));
        sync_all(&mini, &book, &air);
        air.update_teammate_on_log("t1", &fields(serde_json::json!({ "reports_to": "boss" }))).unwrap();
        sync_all(&mini, &book, &air);
        for m in [&mini, &book, &air] {
            assert_eq!(on_log(m, "t1").unwrap().reports_to.as_deref(), Some("boss"));
        }
        // Written into the access record, it is no field of it.
        put(&book, now_ms() + 1_000, "teammate_access", "boss", "reports_to", serde_json::json!("t1"));
        sync_all(&mini, &book, &air);
        assert_eq!(on_log(&mini, "boss").unwrap().reports_to, None);
    }

    /// X127: a stamp is its author's word, and once the central host
    /// referees, no stamp decides a home. A member that writes a home
    /// naming itself, dated before the hire, after the central host
    /// confirmed the hiring host's claim, proves nothing: the home stays,
    /// and that member's access change counts nowhere.
    #[tokio::test]
    async fn a_back_dated_claim_after_the_central_host_confirmed_a_home_proves_nothing() {
        let (_homes, mini, book, air) = refereed_account().await;
        hire(&book, "t1", "ws", "Mira", serde_json::json!({}));
        sync_all(&mini, &book, &air);
        put(&air, 1, "teammate_access", "t1", "home", serde_json::json!("air"));
        put(&air, now_ms() + 1_000, "teammate_access", "t1", "spend_per_day", serde_json::json!(500.0));
        sync_all(&mini, &book, &air);
        for m in [&mini, &book, &air] {
            let t = on_log(m, "t1").unwrap();
            assert_eq!((t.home.as_deref(), t.home_epoch, t.access.spend_per_day), (Some("book"), 1, Some(20.0)));
        }
    }

    /// X127: no member takes a pause back. A `paused_at` written later but
    /// dated before the pause leaves the teammate paused; one dated after
    /// its own change reads as never set; the home resumes one dated ahead,
    /// and a pause made after that resume still counts.
    #[tokio::test]
    async fn a_member_cannot_take_a_pause_back_by_writing_an_older_one() {
        let (_homes, mini, book, air) = refereed_account().await;
        hire(&book, "t1", "ws", "Mira", serde_json::json!({}));
        sync_all(&mini, &book, &air);
        air.pause_on_log("t1").unwrap();
        put(&air, now_ms() + 1_000, "teammate", "t1", "paused_at", serde_json::json!(0));
        sync_all(&mini, &book, &air);
        for m in [&mini, &book, &air] {
            assert!(on_log(m, "t1").unwrap().paused);
        }
        book.resume_on_log("t1").unwrap();
        let ahead = now_ms() + 3_600_000;
        put(&air, ahead - 1, "teammate", "t1", "paused_at", serde_json::json!(ahead + 864_000_000));
        sync_all(&mini, &book, &air);
        for m in [&mini, &book, &air] {
            assert!(!on_log(m, "t1").unwrap().paused);
        }
        put(&air, ahead, "teammate", "t1", "paused_at", serde_json::json!(ahead));
        sync_all(&mini, &book, &air);
        assert!(on_log(&book, "t1").unwrap().paused);
        book.resume_on_log("t1").unwrap();
        sync_all(&mini, &book, &air);
        for m in [&mini, &book, &air] {
            assert!(!on_log(m, "t1").unwrap().paused);
        }
        // That resume lands after the pause dated ahead; a pause made now
        // still lands after it.
        mini.pause_on_log("t1").unwrap();
        sync_all(&mini, &book, &air);
        for m in [&mini, &book, &air] {
            assert!(on_log(m, "t1").unwrap().paused);
        }
    }

    #[tokio::test]
    async fn the_sign_ins_start_with_gh_and_gcloud() {
        let (_h, book) = member("book").await;
        assert_eq!(
            book.sign_ins(),
            [
                sign_in("gh", "gh", "gh auth login --web", "gh auth status"),
                sign_in("gcloud", "gcloud", "gcloud auth login", "gcloud auth print-access-token"),
            ]
        );
    }

    #[tokio::test]
    async fn sign_in_entries_changed_on_two_unlinked_members_meet_at_the_later_change() {
        let (_a, book) = member("book").await;
        let (_b, mini) = member("mini").await;
        let npm = sign_in("npm-1", "npm", "npm login", "npm whoami");
        book.set_sign_ins(&[sign_in("gh", "gh", "gh auth login --web", "gh auth status"), npm.clone()]).unwrap();
        // A moment later, studio-mini edits gh's check, apart.
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        let gh = sign_in("gh", "GitHub", "gh auth login --web", "gh auth status --hostname github.com");
        mini.set_sign_ins(&[gh.clone(), sign_in("gcloud", "gcloud", "gcloud auth login", "gcloud auth print-access-token")]).unwrap();
        sync(&book, &mini);
        // gcloud, removed on the MacBook, stays removed; gh has the later
        // edit; npm is there on both.
        assert_eq!(book.sign_ins(), mini.sign_ins());
        assert_eq!(book.sign_ins(), [gh, npm]);
    }

    #[tokio::test]
    async fn a_sign_in_needs_a_name_and_both_commands() {
        let (_h, book) = member("book").await;
        assert!(book.set_sign_ins(&[sign_in("x", "x", "", "true")]).is_err());
    }

    fn names(mgr: &SessionManager) -> Vec<String> {
        let mut n: Vec<String> = mgr.list_workspaces().into_iter().map(|w| w.name).collect();
        n.sort();
        n
    }

    #[tokio::test]
    async fn a_workspace_renamed_on_one_member_is_renamed_on_the_other() {
        let (_h1, book) = member("book").await;
        let (_h2, mini) = member("mini").await;
        let personal = book.list_workspaces()[0].clone();
        book.update_workspace(WorkspaceUpdate {
            id: personal.id.clone(),
            name: Some("Home".into()),
            color: None,
            section_ids: None,
            claude_profile: None,
        })
        .unwrap();
        sync(&book, &mini);
        // Each member's own "Personal" until the user merges them, and the
        // renamed one on both.
        assert_eq!(names(&mini), ["Home", "Personal"]);
        assert_eq!(names(&book), ["Home", "Personal"]);
        let ids = |m: &SessionManager| {
            let mut ids: Vec<String> = m.list_workspaces().into_iter().map(|w| w.id).collect();
            ids.sort();
            ids
        };
        assert_eq!(ids(&book), ids(&mini));
    }

    fn section(mgr: &SessionManager, name: &str) -> Section {
        mgr.list_sections()
            .into_iter()
            .find(|s| s.name == name)
            .unwrap_or_else(|| panic!("no section {name}"))
    }

    #[tokio::test]
    async fn a_sections_projects_are_this_members_clones_and_the_rest_are_missing() {
        let shop = crate::git::tests::repo().await;
        let blog = crate::git::tests::repo().await;
        // Test repositories share their first commit; their origins tell
        // them apart, as for real ones.
        crate::git::git(
            shop.path(),
            &[
                "remote",
                "add",
                "origin",
                "https://github.com/acme/shop.git",
            ],
        )
        .await
        .unwrap();
        crate::git::git(
            blog.path(),
            &["remote", "add", "origin", "git@github.com:acme/blog.git"],
        )
        .await
        .unwrap();
        let (_h1, book) = member("book").await;
        let (_h2, mini) = member("mini").await;
        let ws = book.list_workspaces()[0].clone();
        let work = book.create_section(&ws.id, "1devstudio").unwrap();
        book.section_add_project(&work.id, &shop.path().display().to_string())
            .await
            .unwrap();
        book.section_add_project(&work.id, &blog.path().display().to_string())
            .await
            .unwrap();
        // studio-mini has its own clone of shop, at another path.
        let clone = tempfile::tempdir().unwrap();
        crate::git::git(
            clone.path(),
            &["clone", "-q", &shop.path().display().to_string(), "."],
        )
        .await
        .unwrap();
        crate::git::git(
            clone.path(),
            &[
                "remote",
                "set-url",
                "origin",
                "https://github.com/acme/shop",
            ],
        )
        .await
        .unwrap();
        let mini_shop = mini
            .add_project(&clone.path().display().to_string())
            .await
            .unwrap();

        sync(&book, &mini);
        let on_mini = section(&mini, "1devstudio");
        assert_eq!(on_mini.project_ids, [mini_shop.id.clone()]);
        let blog_root = git::git_text(blog.path(), &["rev-list", "--max-parents=0", "HEAD"])
            .await
            .unwrap();
        assert_eq!(
            on_mini.missing,
            [ProjectIdentity {
                origin: Some("github.com/acme/blog".into()),
                root: Some(blog_root)
            }]
        );
        let on_book = section(&book, "1devstudio");
        assert_eq!(on_book.project_ids.len(), 2);
        assert!(on_book.missing.is_empty(), "{:?}", on_book.missing);

        // Renaming the section on studio-mini keeps blog in it on both.
        mini.update_section(SectionUpdate {
            id: work.id.clone(),
            name: Some("1dev".into()),
            project_ids: None,
            view: None,
        })
        .unwrap();
        sync(&book, &mini);
        assert_eq!(section(&book, "1dev").project_ids, on_book.project_ids);
        assert_eq!(section(&mini, "1dev").missing, on_mini.missing);
    }

    /// Two members with a clone each of one repository, both in the
    /// book's section "1devstudio".
    async fn shared_project() -> (
        Vec<tempfile::TempDir>,
        Arc<SessionManager>,
        Arc<SessionManager>,
        Section,
    ) {
        let shop = crate::git::tests::repo().await;
        crate::git::git(
            shop.path(),
            &[
                "remote",
                "add",
                "origin",
                "https://github.com/acme/shop.git",
            ],
        )
        .await
        .unwrap();
        let clone = tempfile::tempdir().unwrap();
        crate::git::git(
            clone.path(),
            &["clone", "-q", &shop.path().display().to_string(), "."],
        )
        .await
        .unwrap();
        crate::git::git(
            clone.path(),
            &[
                "remote",
                "set-url",
                "origin",
                "https://github.com/acme/shop.git",
            ],
        )
        .await
        .unwrap();
        let (h1, book) = member("book").await;
        let (h2, mini) = member("mini").await;
        let ws = book.list_workspaces()[0].clone();
        let work = book.create_section(&ws.id, "1devstudio").unwrap();
        book.section_add_project(&work.id, &shop.path().display().to_string())
            .await
            .unwrap();
        sync(&book, &mini);
        mini.section_add_project(&work.id, &clone.path().display().to_string())
            .await
            .unwrap();
        sync(&book, &mini);
        (vec![shop, clone, h1, h2], book, mini, work)
    }

    #[tokio::test]
    async fn a_project_removed_on_one_member_goes_on_the_other() {
        let (_dirs, book, mini, work) = shared_project().await;
        assert_eq!(mini.list_projects().len(), 1);
        let shop = book.list_projects()[0].clone();
        book.section_remove_project(&work.id, &shop.id).unwrap();
        sync(&book, &mini);
        assert!(section(&mini, "1devstudio").project_ids.is_empty());
        assert!(
            mini.list_projects().is_empty(),
            "{:?}",
            mini.list_projects()
        );
    }

    #[tokio::test]
    async fn a_project_removed_elsewhere_stays_while_it_has_live_sessions_here() {
        let (_dirs, book, mini, work) = shared_project().await;
        let mini_shop = mini.list_projects()[0].clone();
        let req = SessionCreate {
            name: Some("Keep me".into()),
            agent: Some("none".into()),
            // The workspace holding the shared section, whichever member's
            // "Personal" lists first.
            workspace_id: mini
                .list_workspaces()
                .into_iter()
                .find(|w| w.section_ids.contains(&work.id))
                .map(|w| w.id),
            cols: 80,
            rows: 24,
            ..SessionCreate::new(&mini_shop.id)
        };
        mini.create_session(req).await.unwrap();
        let shop = book.list_projects()[0].clone();
        book.section_remove_project(&work.id, &shop.id).unwrap();
        sync(&book, &mini);
        assert_eq!(mini.list_projects().len(), 1);
        assert!(
            mini.list_sections()
                .iter()
                .any(|s| s.project_ids.contains(&mini_shop.id))
        );
    }

    /// Each workspace's section names, in order, by workspace name.
    fn layout(mgr: &SessionManager) -> Vec<(String, Vec<String>)> {
        let sections = mgr.list_sections();
        let mut out: Vec<(String, Vec<String>)> = mgr
            .list_workspaces()
            .into_iter()
            .map(|w| {
                let names = w
                    .section_ids
                    .iter()
                    .map(|id| sections.iter().find(|s| &s.id == id).unwrap().name.clone())
                    .collect();
                (w.name, names)
            })
            .collect();
        out.sort();
        out
    }

    #[tokio::test]
    async fn a_section_moved_into_a_workspace_deleted_meanwhile_lands_in_the_same_place_on_both() {
        let (_h1, book) = member("book").await;
        let (_h2, mini) = member("mini").await;
        let acme = book
            .create_workspace(WorkspaceCreate {
                name: "Acme".into(),
                color: WorkspaceColor::Blue,
                move_sections: vec![],
                claude_profile: None,
            })
            .unwrap();
        let mini_personal = mini.list_workspaces()[0].clone();
        let side = mini
            .create_section(&mini_personal.id, "Side projects")
            .unwrap();
        sync(&book, &mini);
        // Offline from each other: studio-mini moves a section into Acme
        // while the MacBook deletes Acme, which it sees empty.
        mini.move_section(&side.id, &acme.id).unwrap();
        book.delete_workspace(&acme.id).unwrap();
        sync(&book, &mini);
        assert_eq!(layout(&book), layout(&mini));
        assert!(!book.list_workspaces().iter().any(|w| w.id == acme.id));
        assert!(
            layout(&mini)
                .iter()
                .any(|(_, s)| s.contains(&"Side projects".to_string())),
            "{:?}",
            layout(&mini)
        );
    }

    #[tokio::test]
    async fn sections_reordered_on_one_member_are_in_that_order_on_the_other() {
        let (_h1, book) = member("book").await;
        let (_h2, mini) = member("mini").await;
        let ws = book.list_workspaces()[0].clone();
        let a = book.create_section(&ws.id, "Acme").unwrap();
        let b = book.create_section(&ws.id, "Blog").unwrap();
        sync(&book, &mini);
        let mine = book
            .list_workspaces()
            .into_iter()
            .find(|w| w.id == ws.id)
            .unwrap()
            .section_ids[0]
            .clone();
        book.update_workspace(WorkspaceUpdate {
            id: ws.id.clone(),
            name: None,
            color: None,
            section_ids: Some(vec![b.id.clone(), mine, a.id.clone()]),
            claude_profile: None,
        })
        .unwrap();
        // Meanwhile studio-mini adds one at the end.
        mini.create_section(&ws.id, "Clients").unwrap();
        sync(&book, &mini);
        let expected = ["Blog", "My projects", "Acme", "Clients"]
            .map(String::from)
            .to_vec();
        let on = |m: &SessionManager| {
            m.list_workspaces()
                .into_iter()
                .find(|w| w.id == ws.id)
                .unwrap()
                .section_ids
                .len()
        };
        assert_eq!((on(&book), on(&mini)), (4, 4));
        let names = |m: &SessionManager| {
            let all = m.list_sections();
            m.list_workspaces()
                .into_iter()
                .find(|w| w.id == ws.id)
                .unwrap()
                .section_ids
                .iter()
                .map(|id| all.iter().find(|s| &s.id == id).unwrap().name.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(names(&book), expected);
        assert_eq!(names(&mini), expected);
    }

    fn reload(home: &Path, name: &str) -> Arc<SessionManager> {
        let env: BTreeMap<String, String> = std::env::vars().collect();
        let terminals = TerminalManager::new(home.join("s2.sock"), env);
        let mgr = SessionManager::load(home.join("state.json"), home.join("worktrees"), terminals);
        mgr.attach_account(home.join("account.json"), name).unwrap();
        mgr
    }

    #[tokio::test]
    async fn a_restarted_member_keeps_the_others_workspaces_and_its_count() {
        let (_h1, book) = member("book").await;
        let (h2, mini) = member("mini").await;
        sync(&book, &mini);
        let before = mini.account_version();
        drop(mini);
        let mini = reload(h2.path(), "mini");
        assert_eq!(names(&mini), ["Personal", "Personal"]);
        assert_eq!(mini.account_version(), before);
        // Its next change follows on from its earlier ones, so the other
        // member takes it.
        let w = mini
            .list_workspaces()
            .into_iter()
            .find(|w| book.list_workspaces()[0].id == w.id)
            .unwrap();
        mini.update_workspace(WorkspaceUpdate {
            id: w.id,
            name: Some("Home".into()),
            color: None,
            section_ids: None,
            claude_profile: None,
        })
        .unwrap();
        sync(&book, &mini);
        assert_eq!(names(&book), ["Home", "Personal"]);
    }

    #[tokio::test]
    async fn an_unreadable_log_is_kept_aside_and_made_again_from_the_state() {
        let (_h1, book) = member("book").await;
        let (h2, mini) = member("mini").await;
        // A member in use has made many more changes than its state holds.
        let own = mini.list_workspaces()[0].clone();
        for n in 0..40 {
            mini.update_workspace(WorkspaceUpdate {
                id: own.id.clone(),
                name: Some(format!("Personal {n}")),
                color: None,
                section_ids: None,
                claude_profile: None,
            })
            .unwrap();
        }
        mini.update_workspace(WorkspaceUpdate {
            id: own.id.clone(),
            name: Some("Personal".into()),
            color: None,
            section_ids: None,
            claude_profile: None,
        })
        .unwrap();
        sync(&book, &mini);
        drop(mini);
        std::fs::write(h2.path().join("account.json"), "{ not json").unwrap();
        let mini = reload(h2.path(), "mini");
        let bad: Vec<String> = std::fs::read_dir(h2.path())
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| p.to_string_lossy().ends_with(".bad"))
            .map(|p| std::fs::read_to_string(p).unwrap())
            .collect();
        assert_eq!(bad, ["{ not json"]);
        // The new log counts its changes apart from the lost one, so no
        // member takes one of them for a change it already has.
        let logs = |m: &SessionManager| {
            m.account_version()
                .into_keys()
                .filter(|k| k.starts_with("mini"))
                .count()
        };
        assert_eq!(logs(&mini), 1);
        // The workspaces it had are still there, and still shared: its
        // changes from now on reach a member that saw the old log.
        assert_eq!(names(&mini), ["Personal", "Personal"]);
        sync(&book, &mini);
        let w = book.list_workspaces()[0].clone();
        mini.update_workspace(WorkspaceUpdate {
            id: w.id.clone(),
            name: Some("Home".into()),
            color: None,
            section_ids: None,
            claude_profile: None,
        })
        .unwrap();
        mini.create_section(&w.id, "Clients").unwrap();
        sync(&book, &mini);
        assert_eq!(names(&book), ["Home", "Personal"]);
        assert_eq!(layout(&book), layout(&mini));
        // A central host takes none of its own old changes from a member.
        assert_eq!((logs(&book), logs(&mini)), (2, 1));
    }

    #[tokio::test]
    async fn a_log_named_after_an_older_worker_id_goes_on_under_the_new_one() {
        let (_h1, book) = member("book").await;
        let (h2, mini) = member("mini").await;
        sync(&book, &mini);
        drop(mini);
        // link.json was made again, with a new worker id.
        let mini = reload(h2.path(), "mini2");
        assert_eq!(names(&mini), ["Personal", "Personal"]);
        let sent = Arc::new(Mutex::new(Vec::<Change>::new()));
        let out = sent.clone();
        mini.on_account_change(move |c| out.lock().unwrap().extend(c));
        let ws = mini.list_workspaces()[0].clone();
        mini.create_section(&ws.id, "Clients").unwrap();
        let sent = sent.lock().unwrap().clone();
        assert!(!sent.is_empty());
        assert!(
            sent.iter().all(|c| c.stamp.member.starts_with("mini2.")),
            "{sent:?}"
        );
    }

    #[tokio::test]
    async fn a_merged_workspace_hands_its_sections_and_sessions_to_the_chosen_one_on_every_member()
    {
        let shop = crate::git::tests::repo().await;
        let (_h1, book) = member("book").await;
        let (_h2, mini) = member("mini").await;
        let minis = mini.list_workspaces()[0].clone();
        let mini_section = mini.list_sections()[0].clone();
        let p = mini
            .section_add_project(&mini_section.id, &shop.path().display().to_string())
            .await
            .unwrap();
        let req = SessionCreate {
            name: Some("Fix cart".into()),
            agent: Some("none".into()),
            workspace_id: Some(minis.id.clone()),
            cols: 80,
            rows: 24,
            ..SessionCreate::new(&p.id)
        };
        let session = mini.create_session(req).await.unwrap();
        let books = book.list_workspaces()[0].clone();
        let book_section = book.list_sections()[0].clone();
        sync(&book, &mini);

        // On the MacBook: studio-mini's "Personal" into its own.
        book.merge_workspace(&minis.id, &books.id).unwrap();
        sync(&book, &mini);
        for m in [&book, &mini] {
            let ws = m.list_workspaces();
            assert_eq!(
                ws.iter().map(|w| w.id.clone()).collect::<Vec<_>>(),
                [books.id.clone()]
            );
            assert_eq!(
                ws[0].section_ids,
                [book_section.id.clone(), mini_section.id.clone()]
            );
        }
        let moved = mini
            .list_sessions()
            .into_iter()
            .find(|s| s.id == session.id)
            .unwrap();
        assert_eq!(moved.workspace_id, Some(books.id.clone()));
    }

    #[tokio::test]
    async fn a_workspace_merges_only_into_another_existing_one() {
        let (_h1, book) = member("book").await;
        let ws = book.list_workspaces()[0].clone();
        assert!(book.merge_workspace(&ws.id, &ws.id).is_err());
        assert!(book.merge_workspace(&ws.id, "nowhere").is_err());
        assert!(book.merge_workspace("nowhere", &ws.id).is_err());
        assert_eq!(book.list_workspaces().len(), 1);
    }

    #[tokio::test]
    async fn a_change_stamped_more_than_a_day_ahead_is_refused() {
        use moonlet_proto::types::{ChangeOp, Stamp};
        let (_h1, book) = member("book").await;
        let w = book.list_workspaces()[0].clone();
        let at = |ms: u64, seq: u64, name: &str| Change {
            stamp: Stamp {
                ms,
                n: 0,
                member: "mini.a1b2c3".into(),
            },
            seq,
            kind: "workspace".into(),
            id: w.id.clone(),
            op: ChangeOp::Set {
                field: "name".into(),
                value: serde_json::json!(name),
            },
        };
        let day = 24 * 60 * 60 * 1000;
        // A clock two days fast would win every field from now on, and drag
        // every member's clock with it.
        book.apply_account(vec![at(now_ms() + 2 * day, 1, "From the future")]);
        assert_eq!(book.list_workspaces()[0].name, "Personal");
        assert!(!book.account_version().contains_key("mini.a1b2c3"));
        // An hour fast is a clock that drifted, and is taken.
        book.apply_account(vec![at(now_ms() + 60 * 60 * 1000, 1, "Home")]);
        assert_eq!(book.list_workspaces()[0].name, "Home");
    }

    #[tokio::test]
    async fn a_design_record_set_on_one_member_reads_the_same_on_another_and_a_deleted_one_is_gone() {
        use serde_json::json;
        let (_h1, book) = member("book").await;
        let (_h2, mini) = member("mini").await;
        let heard = Arc::new(Mutex::new(Vec::<String>::new()));
        let out = heard.clone();
        mini.on_account_applied(move |c| out.lock().unwrap().extend(c.iter().map(|c| c.kind.clone())));
        assert!(book.set_design("d-acme", &[("workspace", json!("w-1")), ("slug", json!("acme-web")), ("owner", json!("book"))]));
        // Setting what is already there changes nothing.
        assert!(!book.set_design("d-acme", &[("owner", json!("book"))]));
        sync(&book, &mini);
        let records = mini.design_records();
        assert_eq!(records.len(), 1);
        assert_eq!(records["d-acme"]["slug"], json!("acme-web"));
        assert_eq!(records["d-acme"]["owner"], json!("book"));
        assert!(heard.lock().unwrap().iter().all(|k| k == "design" || k == "member" || k == "workspace" || k == "section"));
        assert!(heard.lock().unwrap().iter().any(|k| k == "design"));
        mini.delete_design("d-acme");
        sync(&book, &mini);
        assert!(book.design_records().is_empty());
    }

    #[tokio::test]
    async fn changes_made_here_are_handed_on_and_changes_from_elsewhere_are_not() {
        let (_h1, book) = member("book").await;
        let (_h2, mini) = member("mini").await;
        let sent = Arc::new(Mutex::new(Vec::<Change>::new()));
        let out = sent.clone();
        mini.on_account_change(move |c| out.lock().unwrap().extend(c));
        sync(&book, &mini);
        assert!(sent.lock().unwrap().is_empty());
        let ws = mini.list_workspaces()[0].clone();
        mini.create_section(&ws.id, "Clients").unwrap();
        let sent = sent.lock().unwrap().clone();
        assert!(!sent.is_empty());
        assert!(
            sent.iter()
                .all(|c| c.stamp.member.starts_with("mini.") && c.kind == "section"),
            "{sent:?}"
        );
        // The new section, field by field, and nothing else.
        let mut fields: Vec<String> = sent
            .iter()
            .map(|c| match &c.op {
                moonlet_proto::types::ChangeOp::Set { field, .. } => field.clone(),
                moonlet_proto::types::ChangeOp::Delete => "delete".into(),
            })
            .collect();
        fields.sort();
        assert_eq!(fields, ["created_at", "name", "order", "view", "workspace"]);
    }

    const YEAR_MS: u64 = 365 * 24 * 60 * 60 * 1000;

    /// Adds to the log saved in `home` the change `make` gives, from this
    /// member's log name and its next number, as a change made while a
    /// clock was wrong would be held; gives that number. Written into the
    /// file rather than made with `MOONLET_TEST_ACCOUNT_CLOCK_MS`, which
    /// would shift the clock of every test running in this process.
    fn held_in_log(home: &Path, make: impl FnOnce(&str, u64) -> serde_json::Value) -> u64 {
        let path = home.join("account.json");
        let mut file: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        let me = file["member"].as_str().unwrap().to_string();
        let seq = file["changes"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|c| c["stamp"]["member"] == me.as_str())
            .map(|c| c["seq"].as_u64().unwrap())
            .max()
            .unwrap_or(0)
            + 1;
        file["changes"].as_array_mut().unwrap().push(make(&me, seq));
        std::fs::write(&path, serde_json::to_vec(&file).unwrap()).unwrap();
        seq
    }

    /// Every batch of changes `mgr` hands on from now, one by one.
    fn batches(mgr: &SessionManager) -> Arc<Mutex<Vec<Vec<Change>>>> {
        let sent = Arc::new(Mutex::new(Vec::new()));
        let out = sent.clone();
        mgr.on_account_change(move |c| out.lock().unwrap().push(c));
        sent
    }

    #[tokio::test]
    async fn changes_stamped_again_are_handed_on_with_the_change_that_stamped_them() {
        use serde_json::json;
        let (home, book) = member("book").await;
        let ws = book.list_workspaces()[0].clone();
        drop(book);
        // While the MacBook's clock said a year ahead, it renamed its
        // workspace, and studio-mini refused the change: its log holds it
        // as that change was made.
        let seq = held_in_log(home.path(), |me, seq| {
            json!({
                "stamp": { "ms": now_ms() + YEAR_MS, "n": 0, "member": me },
                "seq": seq,
                "kind": "workspace",
                "id": ws.id,
                "op": { "set": { "field": "name", "value": "Future" } },
            })
        });
        let book = reload(home.path(), "book");
        let sent = batches(&book);
        // Its clock is right again, and it adds a section. That stamps the
        // rename again first, and the rename goes out with the section, at
        // any moment of an exchange, rather than at the next one.
        book.create_section(&ws.id, "Later").unwrap();
        let sent = sent.lock().unwrap().clone();
        let [batch] = sent.as_slice() else { panic!("one batch: {sent:?}") };
        // Oldest first, as the central host counts them.
        let again = &batch[0];
        assert_eq!(again.seq, seq, "the rename is not handed on first: {batch:?}");
        assert_eq!(
            again.op,
            moonlet_proto::types::ChangeOp::Set { field: "name".into(), value: json!("Future") }
        );
        assert!(again.stamp.ms <= now_ms(), "stamped again by the wall clock: {again:?}");
        let mut fields: Vec<String> = batch[1..]
            .iter()
            .filter(|c| c.kind == "section")
            .map(|c| match &c.op {
                moonlet_proto::types::ChangeOp::Set { field, .. } => field.clone(),
                moonlet_proto::types::ChangeOp::Delete => "delete".into(),
            })
            .collect();
        fields.sort();
        assert_eq!(fields, ["created_at", "name", "order", "view", "workspace"]);
        assert_eq!(batch.len(), 6, "{batch:?}");
    }

    #[tokio::test]
    async fn a_change_stamped_again_in_the_batch_that_made_it_is_handed_on_once() {
        use serde_json::json;
        let (home, mini) = member("mini").await;
        drop(mini);
        // studio-mini took the MacBook's approval while its own clock said
        // a year ahead, before it refereed permissions.
        held_in_log(home.path(), |_, _| {
            json!({
                "stamp": { "ms": now_ms() + YEAR_MS, "n": 0, "member": "book.k3x9q2" },
                "seq": 1,
                "kind": "heavy_approval",
                "id": "github.com/acme/shop",
                "op": { "set": { "field": "commands", "value": ["cargo test"] } },
            })
        });
        let mini = reload(home.path(), "mini");
        let sent = batches(&mini);
        // Its clock is right again, and it starts refereeing: it makes the
        // approval its own, with the stamp it had, and its referee record
        // then stamps that copy again.
        mini.set_central_here(true);
        mini.referee_permissions(None);
        let sent = sent.lock().unwrap().clone();
        let [batch] = sent.as_slice() else { panic!("one batch: {sent:?}") };
        let approvals: Vec<&Change> = batch.iter().filter(|c| c.kind == "heavy_approval").collect();
        let [approval] = approvals.as_slice() else { panic!("the approval once: {batch:?}") };
        assert!(approval.stamp.ms <= now_ms(), "as stamped again: {approval:?}");
        assert!(approval.stamp.member.starts_with("mini."), "{approval:?}");
    }

    /// A repository whose origin is `github.com/acme/<name>`: test
    /// repositories share their first commit, so the origin tells them apart.
    async fn repo_named(name: &str) -> tempfile::TempDir {
        let repo = crate::git::tests::repo().await;
        let url = format!("https://github.com/acme/{name}.git");
        crate::git::git(repo.path(), &["remote", "add", "origin", &url])
            .await
            .unwrap();
        repo
    }

    /// A clone of `repo` with the same origin, as another Mac has it.
    async fn clone_of(repo: &tempfile::TempDir) -> tempfile::TempDir {
        let url = crate::git::git_text(repo.path(), &["remote", "get-url", "origin"])
            .await
            .unwrap();
        let clone = tempfile::tempdir().unwrap();
        crate::git::git(
            clone.path(),
            &["clone", "-q", &repo.path().display().to_string(), "."],
        )
        .await
        .unwrap();
        crate::git::git(clone.path(), &["remote", "set-url", "origin", &url])
            .await
            .unwrap();
        clone
    }

    fn holds(mgr: &SessionManager, section: &str) -> Vec<String> {
        let projects = mgr.list_projects();
        let s = mgr
            .list_sections()
            .into_iter()
            .find(|s| s.id == section)
            .unwrap();
        let mut names: Vec<String> = s
            .project_ids
            .iter()
            .map(|id| {
                projects
                    .iter()
                    .find(|p| &p.id == id)
                    .unwrap()
                    .identity
                    .origin
                    .clone()
                    .unwrap_or_default()
            })
            .chain(
                s.missing
                    .iter()
                    .map(|i| format!("missing {}", i.origin.clone().unwrap_or_default())),
            )
            .collect();
        names.sort();
        names
    }

    #[tokio::test]
    async fn projects_two_members_add_to_one_section_at_once_are_both_kept() {
        let (shop, blog) = (repo_named("shop").await, repo_named("blog").await);
        let (_h1, book) = member("book").await;
        let (_h2, mini) = member("mini").await;
        let ws = book.list_workspaces()[0].clone();
        let work = book.create_section(&ws.id, "1devstudio").unwrap();
        sync(&book, &mini);
        // Apart: each adds a project to the same section.
        book.section_add_project(&work.id, &shop.path().display().to_string())
            .await
            .unwrap();
        mini.section_add_project(&work.id, &blog.path().display().to_string())
            .await
            .unwrap();
        sync(&book, &mini);
        assert_eq!(
            holds(&book, &work.id),
            ["github.com/acme/shop", "missing github.com/acme/blog"]
        );
        assert_eq!(
            holds(&mini, &work.id),
            ["github.com/acme/blog", "missing github.com/acme/shop"]
        );
    }

    #[tokio::test]
    async fn a_section_deleted_with_projects_this_member_lacks_hands_them_on() {
        let shop = repo_named("shop").await;
        let (_h1, book) = member("book").await;
        let (_h2, mini) = member("mini").await;
        let ws = book.list_workspaces()[0].clone();
        let first = book.list_sections()[0].clone();
        let work = book.create_section(&ws.id, "1devstudio").unwrap();
        book.section_add_project(&work.id, &shop.path().display().to_string())
            .await
            .unwrap();
        sync(&book, &mini);
        // studio-mini has no clone of shop, and deletes the section.
        mini.delete_section(&work.id).unwrap();
        sync(&book, &mini);
        assert_eq!(holds(&book, &first.id), ["github.com/acme/shop"]);
        assert_eq!(book.list_projects().len(), 1);
    }

    #[tokio::test]
    async fn a_project_kept_here_for_its_sessions_does_not_come_back_on_the_other_member() {
        let (_dirs, book, mini, work) = shared_project().await;
        let mini_shop = mini.list_projects()[0].clone();
        let req = SessionCreate {
            name: Some("Keep me".into()),
            agent: Some("none".into()),
            workspace_id: mini
                .list_workspaces()
                .into_iter()
                .find(|w| w.section_ids.contains(&work.id))
                .map(|w| w.id),
            cols: 80,
            rows: 24,
            ..SessionCreate::new(&mini_shop.id)
        };
        mini.create_session(req).await.unwrap();
        let shop = book.list_projects()[0].clone();
        book.section_remove_project(&work.id, &shop.id).unwrap();
        sync(&book, &mini);
        // studio-mini then adds another project to the same section.
        let blog = repo_named("blog").await;
        mini.section_add_project(&work.id, &blog.path().display().to_string())
            .await
            .unwrap();
        sync(&book, &mini);
        assert_eq!(holds(&book, &work.id), ["missing github.com/acme/blog"]);
    }

    #[tokio::test]
    async fn a_clone_added_here_is_no_longer_missing() {
        let shop = repo_named("shop").await;
        let (_h1, book) = member("book").await;
        let (_h2, mini) = member("mini").await;
        let ws = book.list_workspaces()[0].clone();
        let work = book.create_section(&ws.id, "1devstudio").unwrap();
        book.section_add_project(&work.id, &shop.path().display().to_string())
            .await
            .unwrap();
        sync(&book, &mini);
        assert_eq!(holds(&mini, &work.id), ["missing github.com/acme/shop"]);
        let clone = clone_of(&shop).await;
        mini.section_add_project(&work.id, &clone.path().display().to_string())
            .await
            .unwrap();
        assert_eq!(holds(&mini, &work.id), ["github.com/acme/shop"]);
    }

    #[tokio::test]
    async fn a_clone_of_a_missing_project_keeps_its_place_in_the_section() {
        let (blog, shop, ledger) = (
            repo_named("blog").await,
            repo_named("shop").await,
            repo_named("ledger").await,
        );
        let (_h1, book) = member("book").await;
        let (_h2, mini) = member("mini").await;
        let first = book.list_sections()[0].clone();
        for repo in [&blog, &shop, &ledger] {
            book.section_add_project(&first.id, &repo.path().display().to_string())
                .await
                .unwrap();
        }
        // studio-mini has blog and ledger, not shop.
        let (mini_blog, mini_ledger) = (clone_of(&blog).await, clone_of(&ledger).await);
        for clone in [&mini_blog, &mini_ledger] {
            mini.add_project(&clone.path().display().to_string())
                .await
                .unwrap();
        }
        sync(&book, &mini);
        let before = mini.account_version();
        let mini_shop = clone_of(&shop).await;
        mini.section_add_project(&first.id, &mini_shop.path().display().to_string())
            .await
            .unwrap();
        let order = [
            "github.com/acme/blog",
            "github.com/acme/shop",
            "github.com/acme/ledger",
        ];
        assert_eq!(holds_in_order(&mini, &first.id), order);
        assert!(section(&mini, &first.name).missing.is_empty());
        let sent: Vec<String> = mini
            .account_changes_for(&before)
            .into_iter()
            .filter(|c| c.id == first.id)
            .map(|c| format!("{:?}", c.op))
            .collect();
        assert!(sent.is_empty(), "{sent:?}");
        sync(&book, &mini);
        assert_eq!(holds_in_order(&book, &first.id), order);
    }

    #[tokio::test]
    async fn the_log_is_readable_only_by_the_user() {
        use std::os::unix::fs::PermissionsExt;
        let (home, _book) = member("book").await;
        let mode = std::fs::metadata(home.path().join("account.json"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[tokio::test]
    async fn an_edit_whose_state_could_not_be_saved_does_not_come_back_after_a_restart() {
        use std::os::unix::fs::PermissionsExt;
        let state = tempfile::tempdir().unwrap();
        let logs = tempfile::tempdir().unwrap();
        let env: BTreeMap<String, String> = std::env::vars().collect();
        let load = || {
            let mgr = SessionManager::load(
                state.path().join("state.json"),
                state.path().join("worktrees"),
                TerminalManager::new(logs.path().join("s.sock"), env.clone()),
            );
            mgr.attach_account(logs.path().join("account.json"), "book")
                .unwrap();
            mgr
        };
        let book = load();
        let ws = book.list_workspaces()[0].clone();
        // The state's folder cannot be written: the rename fails.
        std::fs::set_permissions(state.path(), std::fs::Permissions::from_mode(0o500)).unwrap();
        let failed = book.update_workspace(WorkspaceUpdate {
            id: ws.id.clone(),
            name: Some("Home".into()),
            color: None,
            section_ids: None,
            claude_profile: None,
        });
        std::fs::set_permissions(state.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
        assert!(failed.is_err());
        drop(book);
        assert_eq!(load().list_workspaces()[0].name, "Personal");
    }

    #[tokio::test]
    async fn members_that_deleted_the_last_workspaces_apart_make_the_same_one_and_fill_it_alike() {
        let (_h1, book) = member("book").await;
        let (_h2, mini) = member("mini").await;
        sync(&book, &mini);
        // Apart, each deletes one of the two "Personal" workspaces, with its
        // section: together they leave none.
        let ids: Vec<String> = book.list_workspaces().into_iter().map(|w| w.id).collect();
        for (m, id) in [(&book, &ids[0]), (&mini, &ids[1])] {
            let w = m
                .list_workspaces()
                .into_iter()
                .find(|w| &w.id == id)
                .unwrap();
            for s in &w.section_ids {
                m.delete_section(s).unwrap();
            }
            m.delete_workspace(id).unwrap();
        }
        sync(&book, &mini);
        let names = |m: &SessionManager| {
            m.list_workspaces()
                .into_iter()
                .map(|w| (w.id, w.name))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            names(&book),
            [("default".to_string(), "Personal".to_string())]
        );
        assert_eq!(names(&mini), names(&book));
        // A section made in it on one member is in it on the other.
        book.create_section("default", "Clients").unwrap();
        book.update_workspace(WorkspaceUpdate {
            id: "default".into(),
            name: Some("Home".into()),
            color: None,
            section_ids: None,
            claude_profile: None,
        })
        .unwrap();
        sync(&book, &mini);
        let clients = |m: &SessionManager| {
            let all = m.list_sections();
            m.list_workspaces()
                .into_iter()
                .map(|w| {
                    (
                        w.name.clone(),
                        w.section_ids
                            .iter()
                            .map(|id| all.iter().find(|s| &s.id == id).unwrap().name.clone())
                            .collect::<Vec<_>>(),
                    )
                })
                .collect::<Vec<_>>()
        };
        let both = [(
            "Home".to_string(),
            vec!["My projects".to_string(), "Clients".to_string()],
        )];
        assert_eq!(clients(&mini), both);
        assert_eq!(clients(&book), both);
    }

    #[tokio::test]
    async fn a_field_that_does_not_fit_takes_its_default() {
        use moonlet_proto::types::{ChangeOp, Stamp};
        let (_h1, book) = member("book").await;
        let at = |seq: u64, field: &str, value: serde_json::Value| Change {
            stamp: Stamp {
                ms: now_ms() + seq,
                n: 0,
                member: "mini.a1b2c3".into(),
            },
            seq,
            kind: "workspace".into(),
            id: "w9".into(),
            op: ChangeOp::Set {
                field: field.into(),
                value,
            },
        };
        book.apply_account(vec![
            at(1, "name", serde_json::json!("  Acme\u{7}\n ")),
            at(2, "color", serde_json::json!("purple")),
            at(3, "created_at", serde_json::json!(1)),
        ]);
        let w = book
            .list_workspaces()
            .into_iter()
            .find(|w| w.id == "w9")
            .unwrap();
        assert_eq!((w.name.as_str(), w.color), ("Acme", WorkspaceColor::Clay));
        book.apply_account(vec![at(4, "name", serde_json::json!(42))]);
        let w = book
            .list_workspaces()
            .into_iter()
            .find(|w| w.id == "w9")
            .unwrap();
        assert_eq!(w.name, "Personal");
    }

    #[tokio::test]
    async fn sessions_from_before_x72_get_records_the_other_members_read() {
        let home = tempfile::tempdir().unwrap();
        std::fs::write(
            home.path().join("state.json"),
            r#"{"version":3,"workspaces":[{"id":"7c1e2a9b0d44","name":"Acme","color":"blue","section_ids":["3f6b8c2d1e90"],"claude_profile":null,"created_at":1790000000000}],"sections":[{"id":"3f6b8c2d1e90","name":"Clients","project_ids":["a1b2c3d4e5f6"],"view":{"group_by":"status","sort_by":"name","filter":[]},"created_at":1790000000001}],"profiles":[],"projects":[{"id":"a1b2c3d4e5f6","name":"shop","path":"/Users/alex/src/shop","base_branch":"main","identity":{"origin":"github.com/acme/shop","root":"9f2c4e1a7b3d5f6e8a0c2e4f6a8b0c2d4e6f8a0b"}}],"sessions":[{"id":"5e7f9a1b3c5d","project_id":"a1b2c3d4e5f6","name":"fix-cart","branch":"moonlet/fix-cart","base":"main","path":"/Users/alex/.moonlet/worktrees/shop/fix-cart","agent":"claude","archived":false,"created_at":1790000000002,"workspace_id":"7c1e2a9b0d44"}]}"#,
        )
        .unwrap();
        // A log from before X72: it has the workspace, but no session.
        std::fs::write(
            home.path().join("account.json"),
            r#"{"member":"book.k3x9q2","changes":[{"stamp":{"ms":1790000000003,"n":0,"member":"book.k3x9q2"},"seq":1,"kind":"workspace","id":"7c1e2a9b0d44","op":{"set":{"field":"name","value":"Acme"}}}]}"#,
        )
        .unwrap();
        let env: BTreeMap<String, String> = std::env::vars().collect();
        let book = SessionManager::load(
            home.path().join("state.json"),
            home.path().join("worktrees"),
            TerminalManager::new(home.path().join("s.sock"), env),
        );
        book.attach_account(home.path().join("account.json"), "book")
            .unwrap();
        let (_h2, mini) = member("mini").await;
        sync(&book, &mini);
        let records = mini.session_records();
        let fix_cart = records.get("5e7f9a1b3c5d").expect("fix-cart's record");
        assert_eq!(
            serde_json::Value::Object(fix_cart.clone().into_iter().collect()),
            serde_json::json!({
                "name": "fix-cart",
                "project": { "origin": "github.com/acme/shop", "root": "9f2c4e1a7b3d5f6e8a0c2e4f6a8b0c2d4e6f8a0b" },
                "workspace": "7c1e2a9b0d44",
                "branch": "moonlet/fix-cart",
                "owner": "book",
                "epoch": 1,
                "created_at": 1790000000002u64,
                "archived": false,
                "model": null,
                "effort": null,
            })
        );
    }

    #[tokio::test]
    async fn a_state_from_before_the_account_becomes_its_changes_with_the_same_ids() {
        let home = tempfile::tempdir().unwrap();
        std::fs::write(
            home.path().join("state.json"),
            r#"{"version":3,"workspaces":[{"id":"7c1e2a9b0d44","name":"Acme","color":"blue","section_ids":["3f6b8c2d1e90"],"claude_profile":null,"created_at":1790000000000}],"sections":[{"id":"3f6b8c2d1e90","name":"Clients","project_ids":[],"view":{"group_by":"status","sort_by":"name","filter":[]},"created_at":1790000000001}],"profiles":[],"projects":[],"sessions":[]}"#,
        )
        .unwrap();
        let env: BTreeMap<String, String> = std::env::vars().collect();
        let book = SessionManager::load(
            home.path().join("state.json"),
            home.path().join("worktrees"),
            TerminalManager::new(home.path().join("s.sock"), env),
        );
        book.attach_account(home.path().join("account.json"), "book")
            .unwrap();
        let (_h2, mini) = member("mini").await;
        sync(&book, &mini);
        let acme = mini
            .list_workspaces()
            .into_iter()
            .find(|w| w.id == "7c1e2a9b0d44")
            .unwrap();
        assert_eq!(
            (acme.name.as_str(), acme.color, acme.section_ids.as_slice()),
            (
                "Acme",
                WorkspaceColor::Blue,
                ["3f6b8c2d1e90".to_string()].as_slice()
            )
        );
        let clients = mini
            .list_sections()
            .into_iter()
            .find(|s| s.id == "3f6b8c2d1e90")
            .unwrap();
        assert_eq!(
            (
                clients.name.as_str(),
                clients.view.group_by.as_str(),
                clients.view.sort_by.as_str()
            ),
            ("Clients", "status", "name")
        );
    }

    #[tokio::test]
    async fn a_log_made_again_gives_way_to_changes_it_had_not_seen_and_keeps_every_bad_file() {
        let (_h1, book) = member("book").await;
        let (h2, mini) = member("mini").await;
        sync(&book, &mini);
        drop(mini);
        let w = book.list_workspaces()[0].clone();
        // A rename studio-mini has not seen when its log is lost, twice.
        book.update_workspace(WorkspaceUpdate {
            id: w.id.clone(),
            name: Some("Home".into()),
            color: None,
            section_ids: None,
            claude_profile: None,
        })
        .unwrap();
        for _ in 0..2 {
            std::fs::write(h2.path().join("account.json"), "{ not json").unwrap();
            drop(reload(h2.path(), "mini"));
        }
        let bad = std::fs::read_dir(h2.path())
            .unwrap()
            .filter(|e| {
                e.as_ref()
                    .unwrap()
                    .file_name()
                    .to_string_lossy()
                    .ends_with(".bad")
            })
            .count();
        assert_eq!(bad, 2);
        let mini = reload(h2.path(), "mini");
        sync(&book, &mini);
        assert!(
            names(&mini).contains(&"Home".to_string()),
            "{:?}",
            names(&mini)
        );
        assert!(
            names(&book).contains(&"Home".to_string()),
            "{:?}",
            names(&book)
        );
    }

    #[tokio::test]
    async fn another_members_section_keeps_its_project_order_through_this_members_changes() {
        let (shop, blog) = (repo_named("shop").await, repo_named("blog").await);
        let (_h1, book) = member("book").await;
        let (_h2, mini) = member("mini").await;
        let first = book.list_sections()[0].clone();
        book.section_add_project(&first.id, &blog.path().display().to_string())
            .await
            .unwrap();
        book.section_add_project(&first.id, &shop.path().display().to_string())
            .await
            .unwrap();
        // studio-mini has shop only.
        let clone = clone_of(&shop).await;
        mini.add_project(&clone.path().display().to_string())
            .await
            .unwrap();
        sync(&book, &mini);
        let before = book.account_version();
        // Any change on studio-mini, not about that section.
        let minis = mini
            .list_workspaces()
            .into_iter()
            .find(|w| {
                !book
                    .list_sections()
                    .iter()
                    .any(|s| w.section_ids.contains(&s.id) && s.id == first.id)
            })
            .unwrap();
        mini.update_workspace(WorkspaceUpdate {
            id: minis.id,
            name: Some("Studio".into()),
            color: None,
            section_ids: None,
            claude_profile: None,
        })
        .unwrap();
        let sent: Vec<String> = mini
            .account_changes_for(&before)
            .into_iter()
            .filter(|c| c.id == first.id)
            .map(|c| format!("{:?}", c.op))
            .collect();
        assert!(sent.is_empty(), "{sent:?}");
        sync(&book, &mini);
        assert_eq!(
            holds_in_order(&book, &first.id),
            ["github.com/acme/blog", "github.com/acme/shop"]
        );
    }

    #[tokio::test]
    async fn projects_reordered_on_one_member_are_in_that_order_on_the_other() {
        let (shop, blog) = (repo_named("shop").await, repo_named("blog").await);
        let (_h1, book) = member("book").await;
        let (_h2, mini) = member("mini").await;
        let first = book.list_sections()[0].clone();
        let b = book
            .section_add_project(&first.id, &blog.path().display().to_string())
            .await
            .unwrap();
        let s = book
            .section_add_project(&first.id, &shop.path().display().to_string())
            .await
            .unwrap();
        let (c1, c2) = (clone_of(&shop).await, clone_of(&blog).await);
        mini.add_project(&c1.path().display().to_string())
            .await
            .unwrap();
        mini.add_project(&c2.path().display().to_string())
            .await
            .unwrap();
        sync(&book, &mini);
        book.update_section(SectionUpdate {
            id: first.id.clone(),
            name: None,
            project_ids: Some(vec![s.id.clone(), b.id.clone()]),
            view: None,
        })
        .unwrap();
        sync(&book, &mini);
        assert_eq!(
            holds_in_order(&mini, &first.id),
            ["github.com/acme/shop", "github.com/acme/blog"]
        );
    }

    #[tokio::test]
    async fn two_checkouts_of_one_repository_on_one_member_both_stay() {
        // Two folders with the same first commit and origin: one project
        // to the account, two here.
        let one = repo_named("shop").await;
        let two = clone_of(&one).await;
        let (_h1, book) = member("book").await;
        let a = book
            .add_project(&one.path().display().to_string())
            .await
            .unwrap();
        let b = book
            .add_project(&two.path().display().to_string())
            .await
            .unwrap();
        let mut ids: Vec<String> = book.list_projects().into_iter().map(|p| p.id).collect();
        ids.sort();
        let mut want = vec![a.id.clone(), b.id.clone()];
        want.sort();
        assert_eq!(ids, want);
        let first = book.list_sections()[0].clone();
        assert!(
            first.project_ids.contains(&a.id) && first.project_ids.contains(&b.id),
            "{first:?}"
        );
    }

    fn holds_in_order(mgr: &SessionManager, section: &str) -> Vec<String> {
        let projects = mgr.list_projects();
        let s = mgr
            .list_sections()
            .into_iter()
            .find(|s| s.id == section)
            .unwrap();
        s.project_ids
            .iter()
            .map(|id| {
                projects
                    .iter()
                    .find(|p| &p.id == id)
                    .unwrap()
                    .identity
                    .origin
                    .clone()
                    .unwrap_or_default()
            })
            .collect()
    }

    #[tokio::test]
    async fn sessions_of_a_merged_workspace_join_the_chosen_one_on_the_other_member_too() {
        let shop = repo_named("shop").await;
        // studio-mini's "Personal" is made first, so it comes before the
        // MacBook's.
        let (_h2, mini) = member("mini").await;
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        let (_h1, book) = member("book").await;
        let minis = mini.list_workspaces()[0].clone();
        let mine = mini.list_sections()[0].clone();
        let p = mini
            .section_add_project(&mine.id, &shop.path().display().to_string())
            .await
            .unwrap();
        // Acme holds shop too, and a session works in it.
        let acme = mini
            .create_workspace(WorkspaceCreate {
                name: "Acme".into(),
                color: WorkspaceColor::Blue,
                move_sections: vec![],
                claude_profile: None,
            })
            .unwrap();
        let work = mini.create_section(&acme.id, "Shop work").unwrap();
        mini.section_add_project(&work.id, &shop.path().display().to_string())
            .await
            .unwrap();
        let req = SessionCreate {
            name: Some("Fix cart".into()),
            agent: Some("none".into()),
            workspace_id: Some(acme.id.clone()),
            cols: 80,
            rows: 24,
            ..SessionCreate::new(&p.id)
        };
        let session = mini.create_session(req).await.unwrap();
        sync(&book, &mini);
        // The MacBook merges Acme into its own "Personal".
        let books = book
            .list_workspaces()
            .into_iter()
            .find(|w| w.id != minis.id && w.id != acme.id)
            .unwrap();
        book.merge_workspace(&acme.id, &books.id).unwrap();
        sync(&book, &mini);
        let moved = mini
            .list_sessions()
            .into_iter()
            .find(|s| s.id == session.id)
            .unwrap();
        assert_eq!(moved.workspace_id, Some(books.id.clone()));
        // Its record follows it there on every member (X72).
        sync(&book, &mini);
        assert_eq!(
            book.session_records()[&session.id]["workspace"],
            serde_json::json!(books.id)
        );
    }

    #[tokio::test]
    async fn only_its_maker_and_the_central_host_move_a_session_and_its_owner_records_it_then() {
        let shop = repo_named("shop").await;
        let (_h1, book) = member("book").await;
        let (_h2, mini) = member("mini").await;
        let mine = book.list_sections()[0].clone();
        let p = book
            .section_add_project(&mine.id, &shop.path().display().to_string())
            .await
            .unwrap();
        let session = book
            .create_session(SessionCreate {
                name: Some("Fix cart".into()),
                agent: Some("none".into()),
                cols: 80,
                rows: 24,
                ..SessionCreate::new(&p.id)
            })
            .await
            .unwrap();
        sync(&book, &mini);
        // studio-mini is the MacBook's central host.
        book.set_central_account(Some("mini".into()));
        assert_eq!(mini.session_records()[&session.id]["epoch"], serde_json::json!(1));
        // studio-mini, the central host (its log names no other account),
        // takes the session.
        assert!(mini.set_session_owner(&session.id, "mini", 2, None));
        sync(&book, &mini);
        let r = &book.session_records()[&session.id];
        assert_eq!((&r["owner"], &r["epoch"]), (&serde_json::json!("mini"), &serde_json::json!(2)));
        // Another member's word on who owns it does not count.
        let forged = Change {
            stamp: moonlet_proto::types::Stamp { ms: now_ms() + 5, n: 0, member: "air.k3x9q2".into() },
            seq: 1,
            kind: "session".into(),
            id: session.id.clone(),
            op: moonlet_proto::types::ChangeOp::Set { field: "owner".into(), value: serde_json::json!("air") },
        };
        mini.apply_account(vec![forged]);
        assert_eq!(mini.session_records()[&session.id]["owner"], serde_json::json!("mini"));
        // The MacBook no longer records it: a rename there stays there.
        book.update(moonlet_proto::methods::SessionUpdate { id: session.id.clone(), name: Some("Renamed on the MacBook".into()), layout: None, task: None, workspace_id: None, ..Default::default() })
            .unwrap();
        sync(&book, &mini);
        assert_eq!(mini.session_records()[&session.id]["name"], serde_json::json!("Fix cart"));
    }

    #[tokio::test]
    async fn a_session_handed_to_the_central_host_stays_the_central_hosts_while_a_new_one_has_not_answered() {
        let shop = repo_named("shop").await;
        let (_h1, book) = member("book").await;
        let (_h2, mini) = member("mini").await;
        let (_h3, air) = member("air").await;
        let mine = book.list_sections()[0].clone();
        let p = book.section_add_project(&mine.id, &shop.path().display().to_string()).await.unwrap();
        let session = book
            .create_session(SessionCreate { name: Some("Fix cart".into()), agent: Some("none".into()), cols: 80, rows: 24, ..SessionCreate::new(&p.id) })
            .await
            .unwrap();
        for m in [&book, &air] {
            m.set_central_here(false);
            m.set_central_account(Some("mini".into()));
        }
        sync(&book, &mini);
        assert!(mini.set_session_owner(&session.id, "mini", 2, None));
        sync(&mini, &book);
        let moved = book.session_moved_at(&session.id);
        assert!(moved.is_some());
        linked_anew(&book);
        let r = &book.session_records()[&session.id];
        assert_eq!((&r["owner"], &r["epoch"]), (&serde_json::json!("mini"), &serde_json::json!(2)));
        assert!(book.sessions_made_here().contains(&session.id));
        assert_eq!(book.session_moved_at(&session.id), moved);
        // Nor does it name the maker of a session the Air says it made: that
        // is the referee's to do.
        let (air_log, count) = air.own_log().unwrap();
        let (_, before) = book.own_log().unwrap();
        book.apply_account(vec![Change {
            stamp: moonlet_proto::types::Stamp { ms: now_ms(), n: 0, member: air_log },
            seq: count + 1,
            kind: "session".into(),
            id: "0a1b2c3d4e5f".into(),
            op: moonlet_proto::types::ChangeOp::Set { field: "owner".into(), value: serde_json::json!("air") },
        }]);
        assert_eq!(book.own_log().unwrap().1, before);
    }

    #[tokio::test]
    async fn a_session_the_account_gives_another_member_is_no_longer_listed_as_this_members() {
        let shop = repo_named("shop").await;
        let (_h1, book) = member("book").await;
        let (_h2, mini) = member("mini").await;
        let mine = book.list_sections()[0].clone();
        let p = book
            .section_add_project(&mine.id, &shop.path().display().to_string())
            .await
            .unwrap();
        let new = |name: &str| SessionCreate {
            name: Some(name.into()),
            agent: Some("none".into()),
            cols: 80,
            rows: 24,
            ..SessionCreate::new(&p.id)
        };
        let moved = book.create_session(new("Fix cart")).await.unwrap();
        book.create_session(new("Docs pass")).await.unwrap();
        sync(&book, &mini);
        book.set_central_account(Some("mini".into()));
        let names = |m: &SessionManager| m.listed_sessions().into_iter().map(|s| s.name).collect::<Vec<_>>();
        assert_eq!(names(&book), ["Fix cart", "Docs pass"]);

        // studio-mini takes Fix cart; the MacBook has not let go of it yet.
        assert!(mini.set_session_owner(&moved.id, "mini", 2, None));
        sync(&book, &mini);
        assert_eq!(names(&book), ["Docs pass"]);
        assert!(book.session(&moved.id).is_ok(), "still here until it is let go of");
        // Taken over anyway while studio-mini was offline: the MacBook runs
        // it before the account says so.
        book.keep_listed(&moved.id, true);
        assert_eq!(names(&book), ["Fix cart", "Docs pass"]);
        book.keep_listed(&moved.id, false);
        assert_eq!(names(&book), ["Docs pass"]);
    }

    #[tokio::test]
    async fn the_account_says_which_sessions_a_member_made_and_when_each_last_moved() {
        let shop = repo_named("shop").await;
        let (_h1, book) = member("book").await;
        let (_h2, mini) = member("mini").await;
        let mine = book.list_sections()[0].clone();
        let p = book
            .section_add_project(&mine.id, &shop.path().display().to_string())
            .await
            .unwrap();
        let session = book
            .create_session(SessionCreate {
                name: Some("Fix cart".into()),
                agent: Some("none".into()),
                cols: 80,
                rows: 24,
                ..SessionCreate::new(&p.id)
            })
            .await
            .unwrap();
        sync(&book, &mini);
        book.set_central_account(Some("mini".into()));
        assert_eq!(book.sessions_made_here(), std::collections::BTreeSet::from([session.id.clone()]));
        assert!(mini.sessions_made_here().is_empty(), "studio-mini made none");

        let before = now_ms();
        assert!(mini.set_session_owner(&session.id, "mini", 2, None));
        sync(&book, &mini);
        let moved = book.session_moved_at(&session.id).expect("moved");
        assert!(moved >= before && moved <= now_ms(), "{moved} not in {before}..");
        assert_eq!(mini.session_moved_at(&session.id), Some(moved));
        // Still the MacBook's making, whoever runs it now.
        assert_eq!(book.sessions_made_here(), std::collections::BTreeSet::from([session.id.clone()]));
        assert_eq!(book.session_moved_at("no-such-session"), None);
    }

    /// The MacBook's session "Fix cart", made on `book` and known to `mini`.
    async fn fix_cart_known_to(book: &SessionManager, mini: &SessionManager) -> Session {
        let shop = repo_named("shop").await;
        let mine = book.list_sections()[0].clone();
        let p = book
            .section_add_project(&mine.id, &shop.path().display().to_string())
            .await
            .unwrap();
        let session = book
            .create_session(SessionCreate {
                name: Some("Fix cart".into()),
                agent: Some("none".into()),
                cols: 80,
                rows: 24,
                ..SessionCreate::new(&p.id)
            })
            .await
            .unwrap();
        sync(book, mini);
        session
    }

    /// A change to session `id` from log `member`, `ms` from now.
    fn session_change(member: &str, seq: u64, ms: u64, id: &str, op: moonlet_proto::types::ChangeOp) -> Change {
        Change {
            stamp: moonlet_proto::types::Stamp { ms: now_ms() + ms, n: 0, member: member.into() },
            seq,
            kind: "session".into(),
            id: id.into(),
            op,
        }
    }

    fn set_op(field: &str, value: serde_json::Value) -> moonlet_proto::types::ChangeOp {
        moonlet_proto::types::ChangeOp::Set { field: field.into(), value }
    }

    #[tokio::test]
    async fn a_session_read_before_a_change_reads_changed_after_it() {
        let (_h, mini) = member("mini").await;
        let book = "book.k3x9q2";
        let owner = set_op("owner", serde_json::json!("book"));
        mini.apply_account(vec![
            session_change(book, 1, 0, "fix-cart", owner),
            session_change(book, 2, 1, "fix-cart", set_op("name", serde_json::json!("Fix the cart"))),
        ]);
        // Read once, so what follows reads after it.
        assert_eq!(mini.session_record("fix-cart").unwrap()["name"], serde_json::json!("Fix the cart"));
        assert!(mini.ended_sessions().is_empty());
        mini.apply_account(vec![
            session_change(book, 3, 2, "fix-cart", set_op("name", serde_json::json!("Round the cart total"))),
            session_change(book, 4, 3, "fix-cart", set_op("archived", serde_json::json!(true))),
        ]);
        assert_eq!(mini.session_record("fix-cart").unwrap()["name"], serde_json::json!("Round the cart total"));
        assert_eq!(mini.session_records()["fix-cart"]["archived"], serde_json::json!(true));
        assert_eq!(mini.ended_sessions(), std::collections::BTreeSet::from(["fix-cart".to_string()]));
        // A session this member names an owner of reads so at once too.
        assert!(mini.set_session_owner("fix-cart", "air", 2, None));
        assert_eq!(mini.session_record("fix-cart").unwrap()["owner"], serde_json::json!("air"));
    }

    #[tokio::test]
    async fn only_an_archived_or_deleted_session_has_ended() {
        let (_h, mini) = member("mini").await;
        let book = "book.k3x9q2";
        let owner = || set_op("owner", serde_json::json!("book"));
        let archived = |yes: bool| set_op("archived", serde_json::json!(yes));
        mini.apply_account(vec![
            session_change(book, 1, 0, "fix-cart", owner()),
            session_change(book, 2, 1, "fix-cart", archived(false)),
            session_change(book, 3, 2, "old-menu", owner()),
            session_change(book, 4, 3, "old-menu", archived(true)),
            session_change(book, 5, 4, "spike", owner()),
            session_change(book, 6, 5, "spike", moonlet_proto::types::ChangeOp::Delete),
            // studio-air's delete of the MacBook's session does not count.
            session_change(book, 7, 6, "checkout", owner()),
            session_change("air.p7d2m4", 1, 7, "checkout", moonlet_proto::types::ChangeOp::Delete),
        ]);
        assert_eq!(
            mini.ended_sessions(),
            std::collections::BTreeSet::from(["old-menu".to_string(), "spike".to_string()])
        );
        // A member without an account knows of no session, ended or not.
        let home = tempfile::tempdir().unwrap();
        let env: BTreeMap<String, String> = std::env::vars().collect();
        let alone = SessionManager::load(
            home.path().join("state.json"),
            home.path().join("worktrees"),
            TerminalManager::new(home.path().join("s.sock"), env),
        );
        assert!(alone.ended_sessions().is_empty());
    }

    #[tokio::test]
    async fn a_session_the_central_host_moved_stays_moved_whatever_its_maker_says_later() {
        let (_h1, book) = member("book").await;
        let (_h2, mini) = member("mini").await;
        let session = fix_cart_known_to(&book, &mini).await;
        // studio-mini, the central host, takes it.
        assert!(mini.set_session_owner(&session.id, "mini", 2, None));
        // The MacBook, its maker, says later that it owns it again, pinned.
        mini.apply_account(vec![
            session_change("book.k3x9q2", 1, 5_000, &session.id, set_op("owner", serde_json::json!("book"))),
            session_change("book.k3x9q2", 2, 5_001, &session.id, set_op("epoch", serde_json::json!(3))),
            session_change("book.k3x9q2", 3, 5_002, &session.id, set_op("pinned", serde_json::json!("book"))),
        ]);
        let r = &mini.session_records()[&session.id];
        assert_eq!(
            (&r["owner"], &r["epoch"], &r["pinned"]),
            (&serde_json::json!("mini"), &serde_json::json!(2), &serde_json::Value::Null)
        );
    }

    #[tokio::test]
    async fn once_a_session_moves_only_its_new_owner_changes_it() {
        let (_h1, book) = member("book").await;
        let (_h2, mini) = member("mini").await;
        let session = fix_cart_known_to(&book, &mini).await;
        // studio-air renames it before it is studio-air's: that does not count.
        mini.apply_account(vec![session_change(
            "air.p7d2m4",
            1,
            1,
            &session.id,
            set_op("name", serde_json::json!("Named on the Air early")),
        )]);
        // studio-mini, the central host, gives it to studio-air.
        assert!(mini.set_session_owner(&session.id, "air", 2, None));
        assert_eq!(mini.session_records()[&session.id]["name"], serde_json::json!("Fix cart"));
        // From then on studio-air's renames count, and the MacBook's do not,
        // nor does its delete.
        mini.apply_account(vec![
            session_change("air.p7d2m4", 2, 5_000, &session.id, set_op("name", serde_json::json!("Renamed on the Air"))),
            session_change("book.k3x9q2", 1, 6_000, &session.id, set_op("name", serde_json::json!("Renamed on the MacBook"))),
            session_change("book.k3x9q2", 2, 7_000, &session.id, moonlet_proto::types::ChangeOp::Delete),
        ]);
        let records = mini.session_records();
        assert_eq!(records[&session.id]["name"], serde_json::json!("Renamed on the Air"));
        assert_eq!(records[&session.id]["owner"], serde_json::json!("air"));
    }

    #[tokio::test]
    async fn a_session_the_central_host_took_keeps_its_record_until_it_is_here() {
        let (_h1, book) = member("book").await;
        let (_h2, mini) = member("mini").await;
        let session = fix_cart_known_to(&book, &mini).await;
        // studio-mini takes the session; before it has it, a change comes in.
        assert!(mini.set_session_owner(&session.id, "mini", 2, None));
        let personal = book.list_workspaces()[0].clone();
        book.update_workspace(WorkspaceUpdate {
            id: personal.id.clone(),
            name: Some("Home".into()),
            color: None,
            section_ids: None,
            claude_profile: None,
        })
        .unwrap();
        sync(&book, &mini);
        let r = &mini.session_records()[&session.id];
        assert_eq!((&r["name"], &r["owner"]), (&serde_json::json!("Fix cart"), &serde_json::json!("mini")));
    }

    /// X106: a session moved to another workspace is listed there on every
    /// member, its record following the move.
    #[tokio::test]
    async fn a_session_moved_to_another_workspace_moves_on_every_member() {
        let shop = repo_named("shop").await;
        let path = shop.path().display().to_string();
        let (_h1, book) = member("book").await;
        let (_h2, mini) = member("mini").await;
        let mine = book.list_sections()[0].clone();
        let p = book.section_add_project(&mine.id, &path).await.unwrap();
        let session = book
            .create_session(SessionCreate { name: Some("Fix cart".into()), agent: Some("none".into()), cols: 80, rows: 24, ..SessionCreate::new(&p.id) })
            .await
            .unwrap();
        let acme = book
            .create_workspace(WorkspaceCreate { name: "Acme".into(), color: moonlet_proto::types::WorkspaceColor::Blue, move_sections: vec![], claude_profile: None })
            .unwrap();
        let client = book.create_section(&acme.id, "Client").unwrap();
        book.section_add_project(&client.id, &path).await.unwrap();
        sync(&book, &mini);

        book.update(moonlet_proto::methods::SessionUpdate { id: session.id.clone(), name: None, layout: None, task: None, workspace_id: Some(acme.id.clone()), ..Default::default() })
            .unwrap();
        sync(&book, &mini);

        assert_eq!(mini.session_records()[&session.id]["workspace"], serde_json::json!(acme.id));
    }

    /// X140: the pull requests a session opened, and the ones taken out of
    /// its list, reach every member, and a session that opened none adds
    /// nothing to the log.
    #[tokio::test]
    async fn a_sessions_linked_prs_reach_every_member() {
        use moonlet_proto::types::PrLink;
        let shop = repo_named("shop").await;
        let path = shop.path().display().to_string();
        let (_h1, book) = member("book").await;
        let (_h2, mini) = member("mini").await;
        let mine = book.list_sections()[0].clone();
        let p = book.section_add_project(&mine.id, &path).await.unwrap();
        let fix = book
            .create_session(SessionCreate { name: Some("Fix cart".into()), agent: Some("none".into()), cols: 80, rows: 24, ..SessionCreate::new(&p.id) })
            .await
            .unwrap();
        sync(&book, &mini);
        assert_eq!(mini.session_records()[&fix.id].get("prs"), None);
        assert_eq!(mini.session_records()[&fix.id].get("pr_unlinked"), None);

        let at = std::path::Path::new(&fix.path);
        book.link_pr(at, 12, "https://github.com/acme/shop/pull/12", PrLink::Created, true).unwrap();
        book.link_pr(at, 13, "https://github.com/acme/shop/pull/13", PrLink::Found, true).unwrap();
        sync(&book, &mini);
        let recorded = &mini.session_records()[&fix.id]["prs"];
        let numbers: Vec<_> = recorded.as_array().unwrap().iter().map(|l| (l["number"].as_u64().unwrap(), l["how"].as_str().unwrap().to_string())).collect();
        assert_eq!(numbers, [(12, "created".to_string()), (13, "found".to_string())]);
    }

    /// X130: a session's labels reach every member, and a session never
    /// labelled adds nothing to the log.
    #[tokio::test]
    async fn a_sessions_labels_reach_every_member() {
        use moonlet_proto::types::{SessionLabel, WorkspaceColor};
        let shop = repo_named("shop").await;
        let path = shop.path().display().to_string();
        let (_h1, book) = member("book").await;
        let (_h2, mini) = member("mini").await;
        let mine = book.list_sections()[0].clone();
        let p = book.section_add_project(&mine.id, &path).await.unwrap();
        let fix = book
            .create_session(SessionCreate { name: Some("Fix cart".into()), agent: Some("none".into()), cols: 80, rows: 24, ..SessionCreate::new(&p.id) })
            .await
            .unwrap();
        sync(&book, &mini);
        assert_eq!(mini.session_records()[&fix.id].get("labels"), None);

        let set = |labels: Vec<SessionLabel>| book.update(moonlet_proto::methods::SessionUpdate { id: fix.id.clone(), labels: Some(labels), ..Default::default() }).unwrap();
        set(vec![SessionLabel { name: "Release 0.3".into(), color: WorkspaceColor::Blue }, SessionLabel { name: "Spike".into(), color: WorkspaceColor::Sand }]);
        sync(&book, &mini);
        assert_eq!(
            mini.session_records()[&fix.id]["labels"],
            serde_json::json!([{"name": "Release 0.3", "color": "blue"}, {"name": "Spike", "color": "sand"}])
        );

        set(vec![]);
        sync(&book, &mini);
        assert_eq!(mini.session_records()[&fix.id]["labels"], serde_json::json!([]));
    }

    /// X112: Pin to top and Move under reach every member, so the phone and
    /// the other Macs show the same order.
    #[tokio::test]
    async fn a_pin_to_the_top_and_a_parent_reach_every_member() {
        let shop = repo_named("shop").await;
        let path = shop.path().display().to_string();
        let (_h1, book) = member("book").await;
        let (_h2, mini) = member("mini").await;
        let mine = book.list_sections()[0].clone();
        let p = book.section_add_project(&mine.id, &path).await.unwrap();
        let new = |name: &str| SessionCreate { name: Some(name.into()), agent: Some("none".into()), cols: 80, rows: 24, ..SessionCreate::new(&p.id) };
        let spike = book.create_session(new("Cart spike")).await.unwrap();
        let fix = book.create_session(new("Fix cart")).await.unwrap();
        sync(&book, &mini);

        book.update(moonlet_proto::methods::SessionUpdate { id: fix.id.clone(), pinned_top: Some(true), parent: Some(Some(spike.id.clone())), ..Default::default() })
            .unwrap();
        sync(&book, &mini);
        let r = &mini.session_records()[&fix.id];
        assert_eq!((&r["pinned_top"], &r["parent"]), (&serde_json::json!(true), &serde_json::json!(spike.id)));

        book.update(moonlet_proto::methods::SessionUpdate { id: fix.id.clone(), pinned_top: Some(false), parent: Some(None), ..Default::default() })
            .unwrap();
        sync(&book, &mini);
        let r = &mini.session_records()[&fix.id];
        assert_eq!((&r["pinned_top"], &r["parent"]), (&serde_json::json!(false), &serde_json::Value::Null));
    }

    #[tokio::test]
    async fn another_members_word_on_who_owns_a_session_never_stops_its_owner_recording_it() {
        let (_h1, book) = member("book").await;
        let (_h2, mini) = member("mini").await;
        let session = fix_cart_known_to(&book, &mini).await;
        // studio-air, not the central host, says it owns the MacBook's session.
        book.apply_account(vec![session_change(
            "air.p7d2m4",
            1,
            5_000,
            &session.id,
            set_op("owner", serde_json::json!("air")),
        )]);
        book.update(moonlet_proto::methods::SessionUpdate {
            id: session.id.clone(),
            name: Some("Renamed on the MacBook".into()),
            layout: None,
            task: None,
            workspace_id: None,
            ..Default::default()
        })
        .unwrap();
        sync(&book, &mini);
        let r = &mini.session_records()[&session.id];
        assert_eq!(
            (&r["name"], &r["owner"]),
            (&serde_json::json!("Renamed on the MacBook"), &serde_json::json!("book"))
        );
    }

    #[tokio::test]
    async fn a_member_cannot_claim_another_members_session_nor_make_one_in_its_name() {
        let shop = repo_named("shop").await;
        let (_h1, book) = member("book").await;
        let (_h2, mini) = member("mini").await;
        let mine = book.list_sections()[0].clone();
        let p = book
            .section_add_project(&mine.id, &shop.path().display().to_string())
            .await
            .unwrap();
        let session = book
            .create_session(SessionCreate {
                name: Some("Fix cart".into()),
                agent: Some("none".into()),
                cols: 80,
                rows: 24,
                ..SessionCreate::new(&p.id)
            })
            .await
            .unwrap();
        sync(&book, &mini);
        let at = |n: u64| moonlet_proto::types::Stamp { ms: now_ms() + n, n: 0, member: "air.k3x9q2".into() };
        let forged = |seq: u64, id: &str, field: &str, value: serde_json::Value| Change {
            stamp: at(seq),
            seq,
            kind: "session".into(),
            id: id.into(),
            op: moonlet_proto::types::ChangeOp::Set { field: field.into(), value },
        };
        // Another member takes book's session for itself, and makes one
        // that says it is book's.
        mini.apply_account(vec![
            forged(1, &session.id, "owner", serde_json::json!("air")),
            forged(2, "0a1b2c3d4e5f", "owner", serde_json::json!("book")),
            forged(3, "0a1b2c3d4e5f", "name", serde_json::json!("not book's")),
        ]);
        let records = mini.session_records();
        assert_eq!(records[&session.id]["owner"], serde_json::json!("book"));
        assert!(!records.contains_key("0a1b2c3d4e5f"));
    }

    /// A change from log `member` stamped in 1970, before every real one.
    fn backdated(member: &str, seq: u64, id: &str, op: moonlet_proto::types::ChangeOp) -> Change {
        Change {
            stamp: moonlet_proto::types::Stamp { ms: seq, n: 0, member: member.into() },
            seq,
            kind: "session".into(),
            id: id.into(),
            op,
        }
    }

    #[tokio::test]
    async fn a_member_that_backdates_its_changes_to_a_session_does_not_become_its_maker() {
        let (_h1, book) = member("book").await;
        let (_h2, mini) = member("mini").await;
        let session = fix_cart_known_to(&book, &mini).await;
        book.set_central_account(Some("mini".into()));
        // studio-air stamps its claim before the MacBook made the session.
        mini.apply_account(vec![
            backdated("air.p7d2m4", 1, &session.id, set_op("owner", serde_json::json!("air"))),
            backdated("air.p7d2m4", 2, &session.id, set_op("name", serde_json::json!("Named on the Air"))),
        ]);
        sync(&book, &mini);
        let r = &mini.session_records()[&session.id];
        assert_eq!((&r["owner"], &r["name"]), (&serde_json::json!("book"), &serde_json::json!("Fix cart")));
        // The MacBook goes on recording it.
        book.update(moonlet_proto::methods::SessionUpdate {
            id: session.id.clone(),
            name: Some("Renamed on the MacBook".into()),
            layout: None,
            task: None,
            workspace_id: None,
            ..Default::default()
        })
        .unwrap();
        sync(&book, &mini);
        assert_eq!(mini.session_records()[&session.id]["name"], serde_json::json!("Renamed on the MacBook"));
    }

    #[tokio::test]
    async fn another_members_claim_neither_hides_nor_takes_a_session_its_central_host_had_first() {
        let (_h1, book) = member("book").await;
        let (_h2, mini) = member("mini").await;
        // studio-mini learns of the MacBook's session while it is a member
        // itself, then becomes the central host.
        mini.set_central_account(Some("hub".into()));
        let session = fix_cart_known_to(&book, &mini).await;
        mini.set_central_account(None);
        book.set_central_account(Some("mini".into()));
        // studio-air claims it too, stamped before the MacBook made it.
        mini.apply_account(vec![
            backdated("air.p7d2m4", 1, &session.id, set_op("owner", serde_json::json!("air"))),
            backdated("air.p7d2m4", 2, &session.id, set_op("name", serde_json::json!("Named on the Air"))),
        ]);
        sync(&book, &mini);
        for records in [mini.session_records(), book.session_records()] {
            let r = &records[&session.id];
            assert_eq!((&r["owner"], &r["name"]), (&serde_json::json!("book"), &serde_json::json!("Fix cart")));
        }
    }

    #[tokio::test]
    async fn another_members_delete_never_stops_a_sessions_owner_recording_it() {
        let (_h1, book) = member("book").await;
        let (_h2, mini) = member("mini").await;
        let session = fix_cart_known_to(&book, &mini).await;
        book.set_central_account(Some("mini".into()));
        // studio-air, neither its maker nor the central host, deletes it.
        let delete = session_change("air.p7d2m4", 1, 1, &session.id, moonlet_proto::types::ChangeOp::Delete);
        mini.apply_account(vec![delete.clone()]);
        book.apply_account(vec![delete]);
        book.update(moonlet_proto::methods::SessionUpdate {
            id: session.id.clone(),
            name: Some("Renamed on the MacBook".into()),
            layout: None,
            task: None,
            workspace_id: None,
            ..Default::default()
        })
        .unwrap();
        sync(&book, &mini);
        let r = &mini.session_records()[&session.id];
        assert_eq!((&r["owner"], &r["name"]), (&serde_json::json!("book"), &serde_json::json!("Renamed on the MacBook")));
    }

    #[tokio::test]
    async fn a_former_owner_that_backdates_its_changes_does_not_change_the_session_it_gave_up() {
        let (_h1, book) = member("book").await;
        let (_h2, mini) = member("mini").await;
        let session = fix_cart_known_to(&book, &mini).await;
        // studio-mini, the central host, takes it.
        assert!(mini.set_session_owner(&session.id, "mini", 2, None));
        // The MacBook then stamps a delete as if it still owned it.
        mini.apply_account(vec![backdated("book.k3x9q2", 1, &session.id, moonlet_proto::types::ChangeOp::Delete)]);
        let r = &mini.session_records()[&session.id];
        assert_eq!((&r["owner"], &r["name"]), (&serde_json::json!("mini"), &serde_json::json!("Fix cart")));
    }


    #[tokio::test]
    async fn a_workspace_says_which_member_made_it() {
        let (_h1, book) = member("book").await;
        let (_h2, mini) = member("mini").await;
        book.name_member("Alex's MacBook Pro");
        mini.name_member("studio-mini");
        let acme = book
            .create_workspace(WorkspaceCreate {
                name: "Acme".into(),
                color: WorkspaceColor::Blue,
                move_sections: vec![],
                claude_profile: None,
            })
            .unwrap();
        sync(&book, &mini);
        let made_by = |m: &SessionManager, id: &str| {
            m.list_workspaces()
                .into_iter()
                .find(|w| w.id == id)
                .unwrap()
                .made_by
        };
        assert_eq!(
            made_by(&mini, &acme.id).as_deref(),
            Some("Alex's MacBook Pro")
        );
        let minis = mini.list_workspaces().into_iter().find(|w| {
            w.name == "Personal" && made_by(&mini, &w.id).as_deref() == Some("studio-mini")
        });
        assert!(minis.is_some(), "{:?}", mini.list_workspaces());
        // A new name for the Mac follows.
        book.name_member("Alex's MacBook");
        sync(&book, &mini);
        assert_eq!(made_by(&mini, &acme.id).as_deref(), Some("Alex's MacBook"));
    }

    /// A generated account log of about `n` changes, as a heavy user's
    /// would hold: each session 10 changes from its maker and 3 from the
    /// central host naming it, every fifth moved once (10 more).
    fn generated_log(maker: &str, central: &str, n: usize) -> Vec<Change> {
        let mut out = Vec::new();
        let (mut mine, mut theirs) = (0u64, 0u64);
        let base = 1_760_000_000_000u64;
        let mut i = 0u64;
        while out.len() < n {
            let id = format!("{:012x}", 0x5e55_0000_0000u64 + i);
            let at = base + i * 60_000;
            let fields = [
                ("name", serde_json::json!(format!("Fix the checkout total rounding {i}"))),
                ("project", serde_json::json!({"origin": "github.com/acme/shop", "root": "4f1c2a9e0b7d3c5a8e6f1d2b9c0a7e4f3d5b8c1a"})),
                ("workspace", serde_json::json!("default")),
                ("branch", serde_json::json!(format!("moonlet/fix-checkout-total-{i}"))),
                ("owner", serde_json::json!(log_owner(maker).unwrap())),
                ("epoch", serde_json::json!(1)),
                ("created_at", serde_json::json!(at)),
                ("archived", serde_json::json!(false)),
                ("model", serde_json::json!("opus")),
                ("effort", serde_json::json!("high")),
            ];
            for (k, (f, v)) in fields.iter().enumerate() {
                mine += 1;
                out.push(session_change_at(maker, mine, at + k as u64, &id, set_op(f, v.clone())));
            }
            let named = [("owner", serde_json::json!(log_owner(maker).unwrap())), ("epoch", serde_json::json!(1)), ("pinned", serde_json::Value::Null)];
            for (k, (f, v)) in named.iter().enumerate() {
                theirs += 1;
                out.push(session_change_at(central, theirs, at + 100 + k as u64, &id, set_op(f, v.clone())));
            }
            if i % 5 == 4 {
                for (k, (f, v)) in fields.iter().enumerate() {
                    theirs += 1;
                    out.push(session_change_at(central, theirs, at + 200 + k as u64, &id, set_op(f, v.clone())));
                }
            }
            i += 1;
        }
        out
    }

    fn session_change_at(member: &str, seq: u64, ms: u64, id: &str, op: moonlet_proto::types::ChangeOp) -> Change {
        Change { stamp: moonlet_proto::types::Stamp { ms, n: 0, member: member.into() }, seq, kind: "session".into(), id: id.into(), op }
    }

    #[tokio::test]
    #[ignore = "measures; run by hand with --nocapture"]
    async fn measure_account_log_costs() {
        for n in [1_000usize, 10_000, 100_000, 250_000] {
            let (home, mini) = member("mini").await;
            let central = mini.account_names().pop().unwrap();
            let book = "book.k3x9q2";
            mini.apply_account(generated_log(book, &central, n));
            let path = home.path().join("account.json");
            let bytes = std::fs::metadata(&path).unwrap().len();
            let count = mini.account_changes_for(&Default::default()).len();
            let all = mini.account_changes_for(&Default::default());
            let reply = serde_json::to_vec(&moonlet_proto::methods::AccountSynced { changes: all, version: mini.account_version(), account: None, now_ms: None, more: false }).unwrap();
            // The first part of the whole log, as the central host answers
            // a new member.
            let t = std::time::Instant::now();
            let (page, more) = mini.account_page(&Default::default(), moonlet_proto::methods::ACCOUNT_PAGE_BYTES);
            let page_ms = t.elapsed().as_secs_f64() * 1e3;
            // Load: a fresh manager on a copy of the files.
            let again = tempfile::tempdir().unwrap();
            std::fs::copy(&path, again.path().join("account.json")).unwrap();
            let env: BTreeMap<String, String> = std::env::vars().collect();
            let terminals = TerminalManager::new(again.path().join("s.sock"), env);
            let t = std::time::Instant::now();
            let loaded = SessionManager::load(again.path().join("state.json"), again.path().join("worktrees"), terminals);
            loaded.attach_account(again.path().join("account.json"), "mini").unwrap();
            let load_ms = t.elapsed().as_secs_f64() * 1e3;
            // Apply one change from another member (clone, lay, scan, save).
            let seq = mini.account_version().get(book).copied().unwrap_or(0) + 1;
            let one = session_change_at(book, seq, now_ms(), "000000000001", set_op("name", serde_json::json!("renamed")));
            let t = std::time::Instant::now();
            mini.apply_account(vec![one]);
            let apply_ms = t.elapsed().as_secs_f64() * 1e3;
            // Save alone.
            let log = mini.account.lock().unwrap().as_ref().unwrap().log.clone();
            let t = std::time::Instant::now();
            write_private(&path, &log).unwrap();
            let save_ms = t.elapsed().as_secs_f64() * 1e3;
            let t = std::time::Instant::now();
            let _ = log.clone();
            let clone_ms = t.elapsed().as_secs_f64() * 1e3;
            // A local change: the central host names an owner.
            let t = std::time::Instant::now();
            mini.set_session_owner("000000000002", "air", 2, None);
            let own_ms = t.elapsed().as_secs_f64() * 1e3;
            let t = std::time::Instant::now();
            let records = mini.session_records();
            let view_ms = t.elapsed().as_secs_f64() * 1e3;
            println!(
                "n={count} file={bytes}B ({:.0} B/change) whole_reply={}B ({:.0} B/change) first_part={} changes, more={more}, in {page_ms:.1}ms load={load_ms:.1}ms apply_one={apply_ms:.1}ms save={save_ms:.1}ms clone={clone_ms:.1}ms own_change={own_ms:.1}ms session_view={view_ms:.1}ms sessions={}",
                bytes as f64 / count as f64,
                reply.len(),
                reply.len() as f64 / count as f64,
                page.len(),
                records.len()
            );
        }
    }
}
