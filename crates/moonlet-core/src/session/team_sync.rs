//! Team sync (X127, Step 2): with the switch on for a workspace, its team
//! is the account log's, the same on every host.

use super::*;
use crate::team::HomeAt;
use moonlet_proto::types::HomeWait;
use serde_json::json;

/// The record kinds whose changes can change the team as team sync reads
/// it: the team's own, the switch, the referee that makes access count,
/// the workspaces a teammate belongs to, where each runs, and which host
/// heard of the central host.
pub(super) const TEAM_KINDS: [&str; 8] = ["teammate", "teammate_access", "routine", "team_sync", "referee", "workspace", "teammate_home", "worker"];

/// A teammate of this host's as team sync turns on (X127), and as last
/// taken from the log, each with its projects' identity keys, and whether
/// it left this host since.
pub(super) type OwnTeammate = (Teammate, Vec<String>, Option<(crate::team::Kept, Vec<String>)>, bool);

impl SessionManager {
    /// Takes the team from the log first when what it says of team sync for
    /// workspace `ws` was not taken here yet (X127), as one that could not
    /// be saved: an edit then goes through the log. Refused while it cannot
    /// be: an edit kept here alone would be lost.
    pub(super) fn take_team_sync(&self, ws: &str) -> Result<()> {
        let waits = || self.team_sync_on().is_some_and(|(on, _)| on.contains(ws) != self.team.is_synced(ws));
        if waits() {
            self.sync_team();
            if waits() {
                bail!("this Mac cannot take the team from the account yet, so nothing was changed; try again");
            }
        }
        Ok(())
    }

    /// Brings this host's team in step with the account log (X127): for
    /// each workspace the central host turned team sync on for, this host
    /// first writes its own teammates to the log
    /// ([`Self::bring_team_on_log`]), then lists the team, with what stays on
    /// this host ([`crate::team::Team::adopt`]). A chat whose teammate waits
    /// for a home waits with it. Returns whether the team changed. Called at
    /// start, and whenever the log, the switch or this host's projects
    /// change: never on a tick.
    pub fn sync_team(&self) -> bool {
        let took = self.team_from_log();
        if let Some((before, me)) = &took {
            self.follow_team(before, me);
        }
        let team = self.team.list();
        if let Some(chats) = self.chats.get() {
            team.iter().for_each(|t| self.chats_of(t).into_iter().for_each(|chat| chats.wait(chat, t.home_wait.is_some())));
        }
        if team.iter().any(|t| matches!(t.home_wait, Some(HomeWait::Choose { .. })))
            && let Err(e) = self.say_heard()
        {
            tracing::warn!("the account is not told that this host heard who the central host is: {e:#}");
        }
        if took.is_some() {
            self.emit_team();
        }
        took.is_some()
    }

    /// Takes the team from the log again when the last time could not be
    /// saved (X127).
    pub fn save_team_again(&self) {
        if self.team.is_unsaved() {
            self.sync_team();
        }
    }

    /// Takes the team from the log as [`Self::sync_team`] says. The chats of
    /// a teammate that no longer runs here end first: its home moved, waits
    /// for a word, or it was let go. Returns the team as it was before, each
    /// teammate with its chats, and this host's worker id, when it changed.
    /// Where team sync is locked, a team that was synced before is taken once,
    /// as when the central host turns it off, and the log is not read again.
    fn team_from_log(&self) -> Option<(Vec<(Teammate, Vec<TerminalId>)>, String)> {
        let _one = self.team_switch.lock().unwrap_or_else(|e| e.into_inner());
        if self.team_sync_available() {
            return self.team_read_from_log();
        }
        if self.team.synced().is_empty() {
            return None;
        }
        self.with_homes_on_log(|| self.team_read_from_log())
    }

    fn team_read_from_log(&self) -> Option<(Vec<(Teammate, Vec<TerminalId>)>, String)> {
        let (on, me) = self.team_sync_on()?;
        let live: BTreeSet<String> = self.list_workspaces().into_iter().map(|w| w.id).collect();
        let mut synced: BTreeSet<String> = on.intersection(&live).cloned().collect();
        let was = self.team.synced();
        let newly: BTreeSet<String> = synced.difference(&was).cloned().collect();
        let mut wrote = Vec::new();
        if !newly.is_empty() {
            match self.bring_own_team(&newly) {
                Ok(changes) => wrote = changes,
                Err(e) => {
                    tracing::warn!("this host's teammates are not on the account yet, so their team sync waits: {e:#}");
                    synced.retain(|ws| !newly.contains(ws));
                }
            }
        }
        let untaken: BTreeSet<String> = newly.difference(&synced).cloned().collect();
        let team = self.team_on_log();
        let projects = crate::team::project_keys(&self.state.lock().unwrap().projects);
        let names = self.member_names();
        let rows: Vec<Teammate> = team
            .teammates
            .iter()
            .filter(|t| live.contains(&t.workspace))
            .map(|t| {
                let pair = team.same_name.iter().find_map(|(a, b)| match () {
                    _ if *a == t.id => Some(b.clone()),
                    _ if *b == t.id => Some(a.clone()),
                    _ => None,
                });
                crate::team::from_log(t, &projects, &names, pair)
            })
            .collect();
        let _starts = self.chat_starts.lock().unwrap_or_else(|e| e.into_inner());
        let before: Vec<(Teammate, Vec<TerminalId>)> = self.team.list().into_iter().map(|t| (t.clone(), self.chats_of(&t))).collect();
        let stamps = team.teammates.iter().map(|t| (t.id.clone(), t.stamps.clone())).collect();
        let at = |t: &TeammateOnLog| match &t.home {
            Some(h) if *h == me => HomeAt::Here(t.home_epoch),
            Some(_) => HomeAt::Elsewhere,
            None if t.waits.is_some() => HomeAt::Choose,
            None => HomeAt::Open(t.claims.contains(&me)),
        };
        let let_go = before.iter().filter(|(t, _)| self.let_go_on_account(&t.id)).map(|(t, _)| (t.id.clone(), HomeAt::LetGo));
        let homes: crate::team::Homes = team.teammates.iter().map(|t| (t.id.clone(), at(t))).chain(let_go).collect();
        let leaving = self.team.leaving(&synced, &untaken, &homes, &me);
        let ended: Vec<TerminalId> = before.iter().filter(|(t, _)| leaving.contains(&t.id)).flat_map(|(_, chats)| chats.clone()).collect();
        if let Some(chats) = self.chats.get().filter(|_| !ended.is_empty()) {
            // What they cost until now stays the channel's.
            self.sample_channel_spend(chats, &crate::team::today());
        }
        self.end_chats(ended);
        // The log says so itself: a row may only be missing for a moment.
        for t in before.iter().map(|(t, _)| t).filter(|t| leaving.contains(&t.id) && self.let_go_on_account(&t.id)) {
            self.leave_channels(t);
        }
        self.team.keep_own(&synced, &homes, &wrote);
        let adopted = self.team.adopt(synced, &untaken, rows, stamps, &homes, &me, &|ws| self.projects_of_workspace(ws));
        if !untaken.is_empty() {
            self.team.take_again(leaving);
        }
        match adopted {
            Ok(changed) => {
                // Rules kept for one let go elsewhere go where no session
                // names it; the app's bars say who was let go.
                self.forget_unnamed_rules();
                if changed {
                    self.emit_sessions();
                }
                changed.then_some((before, me))
            }
            Err(e) => {
                tracing::warn!("the team from the account is not saved: {e:#}");
                self.end_chats(before.iter().filter(|(t, _)| self.team.left_unsaved(&t.id)).flat_map(|(_, chats)| chats.clone()));
                None
            }
        }
    }

    /// Makes each chat this host runs for a synced teammate, as it was in
    /// `before`, its channel chats too (ADR 0017), follow what the log now
    /// says of it (X127, [`crate::team::follow`]): another host's change, or
    /// this host's own made through the log. Those that end did so already.
    /// A pause stops its turn as a pause made here does. New settings are
    /// taken by the next agent start, which builds the chat's rules from the
    /// teammate as it is then; access narrowed ends the agent now, so it
    /// does nothing more by the old ones.
    fn follow_team(&self, before: &[(Teammate, Vec<TerminalId>)], me: &str) {
        let after = self.team.list();
        for (was, chats) in before {
            let mut now = after.iter().find(|t| t.id == was.id).cloned();
            if now.is_none() {
                self.settings_asks.forget_teammate(&was.id);
            }
            // With team sync off one of its own names no home, and follows
            // what the log said last as before; so does one that waited for
            // its home already.
            if let Some(own) = now.as_mut().filter(|t| if t.runs_here { !self.team.is_synced(&t.workspace) } else { was.home_wait.is_some() && t.home_wait.is_some() }) {
                (own.home, own.runs_here) = (Some(me.to_string()), true);
            }
            let follow = crate::team::follow(was, now.as_ref(), me);
            if follow.end {
                continue;
            }
            let Some(runtime) = self.chats.get() else { continue };
            for &chat in chats {
                if follow.pause {
                    self.stop_turn_and_queue(chat);
                }
                match follow.relaunch {
                    Some(crate::team::Relaunch::Now) => runtime.stop(chat, false),
                    Some(crate::team::Relaunch::NextMessage) => runtime.restart_next(chat),
                    None => {}
                }
            }
        }
    }

    /// Writes this host's own teammates of `workspaces` to the log, as team
    /// sync turns on for them (X127): routines numbered on this host get
    /// ids of their own first, and projects go by identity key. A project
    /// without a first commit has none, so it is dropped from the
    /// teammate's projects, said in one line.
    fn bring_own_team(&self, workspaces: &BTreeSet<String>) -> Result<Vec<moonlet_proto::types::Change>> {
        self.team.renumber_routines(workspaces, new_routine_id)?;
        let (keys, names): (BTreeMap<String, String>, BTreeMap<String, String>) = {
            let st = self.state.lock().unwrap();
            let keys = st.projects.iter().filter_map(|p| Some((p.id.clone(), crate::account::identity_key(&p.identity)?))).collect();
            (keys, st.projects.iter().map(|p| (p.id.clone(), p.name.clone())).collect())
        };
        let known: BTreeSet<String> = keys.values().cloned().collect();
        let own: Vec<OwnTeammate> = self
            .team
            .unsent()
            .into_iter()
            .map(|(t, k)| (t, Some(k), true))
            .chain(self.team.list().into_iter().map(|t| (self.team.kept(&t.id), t)).map(|(k, t)| (t, k, false)))
            .filter(|(t, ..)| workspaces.contains(&t.workspace))
            .map(|(t, kept, left)| {
                let mut on_log = Vec::new();
                for p in &t.project_ids {
                    match keys.get(p) {
                        Some(k) => on_log.push(k.clone()),
                        None => tracing::info!(
                            "{} has no first commit, so it is dropped from {}'s projects as team sync turns on",
                            names.get(p).map_or(p.as_str(), String::as_str),
                            t.name
                        ),
                    }
                }
                let kept = kept.map(|k| (k.clone(), k.row.project_ids.iter().filter_map(|p| keys.get(p).cloned()).collect()));
                (t, on_log, kept, left)
            })
            .collect();
        self.bring_team_on_log(&own, &known)
    }

    /// Hires teammate `req` on the account log (X127), checked as a hire
    /// made here is, with this host as its home; every host lists it.
    pub(super) fn hire_synced(&self, req: TeamHire) -> Result<Teammate> {
        let t = self.team.would_hire(req, new_id(), now_ms())?;
        let mut teammate = json!({ "workspace": t.workspace, "name": t.name, "role": t.role, "instructions": t.instructions, "color": t.color });
        let mut access = json!({ "projects": self.project_keys_of(&t.project_ids)?, "all_projects": t.all_projects });
        if let Some(m) = &t.model {
            teammate["model"] = json!(m);
        }
        if let Some(e) = &t.effort {
            teammate["effort"] = json!(e);
        }
        if let Some(m) = &t.mode {
            access["mode"] = json!(m);
        }
        let object = |v: serde_json::Value| v.as_object().cloned().unwrap_or_default();
        self.hire_on_log(&t.id, &object(teammate), &object(access))?;
        self.sync_team();
        self.team.get(&t.id).context("the hire is not listed")
    }

    /// Changes synced teammate `now` by `req` (X127), checked as a change
    /// made here is: what every host shows goes on the account log in one
    /// batch, so a part refused there, such as an access field from a host
    /// that is neither its home nor the central host, changes nothing. Its
    /// write folders and today's raised limit stay on its home, and another
    /// host refuses them. A running chat here follows the change as it
    /// follows one made elsewhere ([`Self::sync_team`]); one whose write
    /// folders changed takes them from its next message.
    pub(super) fn update_synced(&self, now: Teammate, mut req: TeamUpdate, relaunch: bool, bin: &Path) -> Result<Teammate> {
        self.team.by_ids_now(&mut req);
        if let Some(home) = now.home.as_ref().filter(|_| self.runs_here(&now).is_err()) {
            let home = now.home_name.as_deref().unwrap_or(home);
            if req.write_dirs.is_some() {
                bail!("{}'s write folders are set on its home, {home}", now.name);
            }
            if req.raise_today.is_some() {
                bail!("{}'s limit for today is raised on its home, {home}", now.name);
            }
        }
        if req.write_dirs.is_some() || req.raise_today.is_some() {
            self.runs_here(&now)?;
        }
        if let Some(dirs) = req.write_dirs.take() {
            req.write_dirs = Some(self.checked_write_dirs(dirs, &now.write_dirs)?);
        }
        let then = self.team.would_update(req.clone())?;
        // A running chat must be able to take new rules before they are
        // saved, as for a change made here.
        let running = self.running_chats(&now);
        if relaunch && !running.is_empty() {
            self.teammate_launch(&then, bin).with_context(|| format!("{}'s chat cannot take the change, so nothing was saved", now.name))?;
        }
        let mut fields = serde_json::Map::new();
        let mut put = |given: bool, field: &str, value: serde_json::Value| {
            if given {
                fields.insert(field.into(), value);
            }
        };
        put(req.name.is_some(), "name", json!(then.name));
        put(req.role.is_some(), "role", json!(then.role));
        put(req.instructions.is_some(), "instructions", json!(then.instructions));
        put(req.color.is_some(), "color", json!(then.color));
        put(req.model.is_some(), "model", json!(then.model));
        put(req.effort.is_some(), "effort", json!(then.effort));
        put(req.reports_to.is_some(), "reports_to", json!(then.reports_to.clone().unwrap_or_default()));
        put(req.mode.is_some(), "mode", json!(then.mode));
        put(req.chat_mode.is_some(), "chat_mode", json!(then.chat_mode));
        put(req.all_projects.is_some(), "all_projects", json!(then.all_projects));
        put(req.connectors.is_some(), "connectors", json!(then.connectors));
        put(req.board_changes.is_some(), "board_changes", json!(then.board_changes));
        put(req.approves_sessions.is_some(), "approves_sessions", json!(then.approves_sessions));
        put(req.edits_team.is_some(), "edits_team", json!(then.edits_team));
        put(req.max_sessions.is_some(), "max_sessions", json!(then.max_sessions.unwrap_or(0)));
        put(req.spend_per_day.is_some(), "spend_per_day", json!(then.spend_per_day.unwrap_or(0.0)));
        if req.project_ids.is_some() {
            // The keys of projects this host has none of stay: another
            // host's projects are not this host's to take away.
            let known: BTreeSet<String> = crate::team::project_keys(&self.state.lock().unwrap().projects).into_keys().collect();
            let on_log = self.team_on_log().teammates.into_iter().find(|t| t.id == now.id).map(|t| t.access.projects).unwrap_or_default();
            let mut keys = self.project_keys_of(&then.project_ids)?;
            keys.extend(on_log.into_iter().filter(|k| !known.contains(k) && !keys.contains(k)).collect::<Vec<_>>());
            fields.insert("projects".into(), json!(keys));
        }
        let routines = match (req.routines.clone(), req.routine.clone(), req.delete_routine.clone()) {
            (Some(_), Some(_), _) | (Some(_), _, Some(_)) => bail!("routines are changed one at a time or as a whole list, not both"),
            (Some(all), None, None) => Some(RoutinesEdit::Whole(all)),
            (None, None, None) => None,
            (None, set, delete) => Some(RoutinesEdit::One { set, delete }),
        };
        self.update_on_log(&now.id, &fields, req.paused, routines)?;
        if req.write_dirs.is_some() || req.raise_today.is_some() {
            self.team.update(TeamUpdate { id: now.id.clone(), write_dirs: req.write_dirs.clone(), raise_today: req.raise_today, ..Default::default() })?;
        }
        self.sync_team();
        if let (Some(chats), true) = (self.chats.get(), req.write_dirs.is_some()) {
            running.iter().for_each(|chat| chats.restart_next(*chat));
        }
        self.emit_team();
        // Resumed, or its limit raised.
        self.catch_up(bin);
        self.team.get(&now.id).with_context(|| format!("no teammate {}", now.id))
    }

    /// Moves synced teammate `id`'s home to member `to`, from home number
    /// `epoch` (X127, [`Self::move_home`]), as this host, the central host,
    /// does at the user's choice, and lists the team again. Gives the
    /// teammate as this host lists it then.
    pub fn move_teammate_home(&self, id: &str, to: &str, epoch: u64) -> Result<Teammate> {
        self.move_home(id, to, epoch)?;
        self.sync_team();
        // With team sync off only its new home lists it.
        let on_log = || self.team_on_log().teammates.iter().find(|t| t.id == id).map(|t| crate::team::from_log(t, &Default::default(), &self.member_names(), None));
        self.team.get(id).or_else(on_log).with_context(|| format!("no teammate {id} on this host"))
    }

    /// The user confirms, on this Mac, what synced teammate `id` may reach
    /// here, its home the central host moved here at number `epoch` (X127):
    /// from then on its chat, its routines and its night run here. Kept on
    /// this Mac alone, never on the log. Refused for a teammate whose home
    /// is another host, and, as [`crate::team::StaleHome`], for a number
    /// that is no longer its home's, or other `access` than it has now. One
    /// that waits for nothing is as it is.
    pub fn confirm_teammate_home(&self, id: &str, epoch: u64, access: &methods::HomeAccess) -> Result<Teammate> {
        let t = self.team.get(id).with_context(|| format!("no teammate {id}"))?;
        let synced = self.team.is_synced(&t.workspace);
        if !synced && t.home_wait != Some(HomeWait::Confirm) {
            bail!("{}'s team is not synced, so it runs here", t.name);
        }
        let me = self.own_log().and_then(|(name, _)| crate::account::log_owner(&name).map(String::from));
        match &t.home {
            Some(h) if Some(h) != me.as_ref() => bail!("{} runs on {}", t.name, t.home_name.as_deref().unwrap_or(h)),
            None => self.runs_here(&t).map(|_| ())?,
            Some(_) => {}
        }
        if t.home_epoch != epoch {
            return Err(crate::team::StaleHome(t.name.clone()).into());
        }
        if t.home_wait == Some(HomeWait::Confirm) {
            self.team.confirm_home(id, epoch, access)?;
            self.sync_team();
            if !synced {
                self.emit_team();
            }
        }
        self.team.get(id).with_context(|| format!("no teammate {id}"))
    }

    /// Takes which members the central host does not reach now (X127), as
    /// it pushes them, or as the central host itself knows them: a
    /// teammate whose home is one of them is listed as away on every
    /// other host, and a message to it is refused there with since when.
    /// Kept in memory only.
    pub fn set_members_away(&self, away: BTreeMap<String, moonlet_proto::types::Away>) {
        if self.team.set_away(away) {
            self.emit_team();
        }
    }

    /// The identity keys of this host's projects `ids`, as a synced
    /// teammate's projects go on the log (X127). A project without a first
    /// commit has none, so it is refused, with what to do.
    fn project_keys_of(&self, ids: &[String]) -> Result<Vec<String>> {
        let st = self.state.lock().unwrap();
        let mut keys = Vec::new();
        for id in ids {
            let p = st.projects.iter().find(|p| &p.id == id).with_context(|| format!("no project {id}"))?;
            let key = crate::account::identity_key(&p.identity).with_context(|| format!("{} has no first commit yet: give the teammate every project, or commit first", p.name))?;
            if !keys.contains(&key) {
                keys.push(key);
            }
        }
        Ok(keys)
    }

    /// Refuses to run teammate `t` here unless this host is its home
    /// (X127): with team sync on, its chat, its routines and its nightly
    /// pass run only there. One whose home the central host has not
    /// confirmed runs nowhere, and a home it moved to waits for the user's
    /// confirmation on that Mac, team sync turned off meanwhile or not. A
    /// home away says since when.
    pub fn runs_here(&self, t: &Teammate) -> Result<()> {
        self.why_not_here(t, &t.name).map_or(Ok(()), |why| Err(anyhow::anyhow!(why)))
    }

    /// Why teammate `t`, called `it`, does not run here
    /// ([`Self::runs_here`]); `None` when it does.
    pub(super) fn why_not_here(&self, t: &Teammate, it: &str) -> Option<String> {
        if self.team.left_unsaved(&t.id) {
            return Some(format!("{it} does not run on this Mac any more"));
        }
        if !self.team.is_synced(&t.workspace) && !matches!(t.home_wait, Some(HomeWait::Confirm | HomeWait::Choose { .. })) {
            return None;
        }
        let me = self.own_log().and_then(|(name, _)| crate::account::log_owner(&name).map(String::from));
        Some(match (&t.home, &t.home_wait) {
            (Some(h), Some(HomeWait::Away { since, asleep })) if Some(h) != me.as_ref() => {
                let how = if *asleep { "asleep" } else { "offline" };
                format!("{it} runs on {}, {how} since {}", t.home_name.as_deref().unwrap_or(h), crate::team::clock(*since))
            }
            (Some(h), _) if Some(h) != me.as_ref() => format!("{it} runs on {}", t.home_name.as_deref().unwrap_or(h)),
            (Some(_), Some(HomeWait::Confirm)) => format!("{it} waits for your confirmation on this Mac"),
            (Some(_), _) => return None,
            (None, Some(HomeWait::Choose { .. })) => format!("{it} waits: choose where it runs. Last on {}.", t.home_name.as_deref().unwrap_or("a Mac that is gone")),
            (None, Some(HomeWait::Claims)) => format!("two hosts claim {it}: choose its home on the central host"),
            (None, _) => format!("{it} waits for the central host to confirm its home"),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::super::*;
    use moonlet_proto::types::{Change, HomeWait};

    /// A host of the account called `name`, with a chat runtime whose
    /// Claude is a fake one.
    async fn host(name: &str) -> (tempfile::TempDir, Arc<SessionManager>, Arc<crate::chat::runtime::ChatManager>) {
        let home = tempfile::tempdir().unwrap();
        let terminals = TerminalManager::new(home.path().join("s.sock"), crate::chat::runtime::tests::fake_claude_env(home.path()));
        let chats = crate::chat::runtime::ChatManager::new(terminals.clone(), home.path().join("chats"));
        let mgr = SessionManager::load(home.path().join("state.json"), home.path().join("worktrees"), terminals);
        mgr.set_chats(chats.clone());
        mgr.attach_account(home.path().join("account.json"), name).unwrap();
        (home, mgr, chats)
    }

    struct Hosts {
        _homes: Vec<tempfile::TempDir>,
        mini: Arc<SessionManager>,
        book: Arc<SessionManager>,
        air: Arc<SessionManager>,
    }

    /// mini, the central host that referees permissions, and two members,
    /// book and air, each calling itself by name.
    async fn hosts() -> Hosts {
        let (a, mini, _) = host("mini").await;
        let (b, book, _) = host("book").await;
        let (c, air, _) = host("air").await;
        book.set_central_account(Some("mini".into()));
        air.set_central_account(Some("mini".into()));
        mini.set_central_here(true);
        mini.referee_permissions(None);
        mini.name_member("Studio mini");
        book.name_member("MacBook");
        air.name_member("Air");
        let h = Hosts { _homes: vec![a, b, c], mini, book, air };
        h.sync();
        h
    }

    impl Hosts {
        fn all(&self) -> [&Arc<SessionManager>; 3] {
            [&self.mini, &self.book, &self.air]
        }

        /// What linked members do through the central host: each gets
        /// what the others wrote.
        fn sync(&self) {
            for _ in 0..2 {
                for m in [&self.book, &self.air] {
                    m.exchange_with(&self.mini, None);
                }
            }
        }
    }

    /// The user confirms home `epoch` on host `m`, with the access its card
    /// shows then.
    fn confirm(m: &SessionManager, id: &str, epoch: u64) -> Result<Teammate> {
        let shown = m.team.get(id).map(|t| t.home_access()).unwrap_or_default();
        m.confirm_teammate_home(id, epoch, &shown)
    }

    fn ws(m: &SessionManager) -> String {
        m.list_workspaces()[0].id.clone()
    }

    fn hire(m: &SessionManager, name: &str) -> Teammate {
        m.hire_teammate(TeamHire { workspace: ws(m), name: name.into(), role: "Reviewer".into(), ..Default::default() }).unwrap()
    }

    /// The changes of `kind` to record `id` that host `m` knows, by the
    /// worker that made each; of every kind but `teammate_home`, the
    /// central host's word, with none.
    fn authors(m: &SessionManager, id: &str, kind: Option<&str>) -> BTreeSet<String> {
        let all: Vec<Change> = m.account_changes_for(&Default::default());
        let of_kind = |c: &&Change| kind.map_or(c.kind != "teammate_home", |k| c.kind == k);
        all.iter().filter(|c| c.id == id).filter(of_kind).filter_map(|c| crate::account::log_owner(&c.stamp.member).map(String::from)).collect()
    }

    /// X127: when the central host turns team sync on, each host writes its
    /// own teammates to the log, with itself as their home, once; every
    /// host then lists them all. Two with one name are both kept and
    /// marked as a pair.
    #[tokio::test]
    async fn each_host_writes_its_own_teammates_to_the_log_once_when_team_sync_turns_on() {
        let h = hosts().await;
        let mira = hire(&h.mini, "Mira");
        let noa = hire(&h.book, "Noa");
        let other_mira = hire(&h.book, "mira");
        h.mini.set_team_sync(&ws(&h.mini), true).unwrap();
        h.sync();
        for m in h.all() {
            let team = m.list_team();
            let listed: Vec<(&str, Option<&str>, Option<&str>)> = team.iter().map(|t| (t.id.as_str(), t.home.as_deref(), t.home_name.as_deref())).collect();
            assert_eq!(
                listed,
                [(mira.id.as_str(), Some("mini"), Some("Studio mini")), (noa.id.as_str(), Some("book"), Some("MacBook")), (other_mira.id.as_str(), Some("book"), Some("MacBook"))]
            );
            assert_eq!(team[0].hired_at, mira.hired_at, "its hire's time is kept");
            assert_eq!((team[0].same_name.as_deref(), team[2].same_name.as_deref(), team[1].same_name.as_deref()), (Some(other_mira.id.as_str()), Some(mira.id.as_str()), None));
        }
        // Each teammate's records come from its own host alone; its home
        // is the central host's confirmation of that host's claim.
        assert_eq!(authors(&h.air, &mira.id, None), BTreeSet::from(["mini".to_string()]));
        assert_eq!(authors(&h.air, &noa.id, None), BTreeSet::from(["book".to_string()]));
        assert_eq!(authors(&h.air, &noa.id, Some("teammate_home")), BTreeSet::from(["mini".to_string()]));
        // Once: a start, or the switch heard again, writes nothing more.
        let counts = |h: &Hosts| h.all().map(|m| m.own_log().unwrap().1);
        let before = counts(&h);
        for m in h.all() {
            m.sync_team();
        }
        h.sync();
        assert_eq!(counts(&h), before);
    }

    /// X127, the first write: the switch reaches the MacBook from its link
    /// while a hire there is under way, between the check of team sync and
    /// the hire's write. The hire still goes on the log, with the MacBook
    /// as its home, and every host lists it. Before, the switch's first
    /// write ran with no Mira to write, and her hire was then kept on the
    /// MacBook alone, never sent.
    #[tokio::test]
    async fn a_hire_under_way_as_the_switch_reaches_its_host_still_goes_on_the_log() {
        let h = hosts().await;
        h.mini.set_team_sync(&ws(&h.mini), true).unwrap();
        let switch = switch_reaches_book_during(&h, crate::session::LocalWrite::Hire);
        let mira = hire(&h.book, "Mira");
        switch.lock().unwrap().take().expect("the switch came during the hire").join().unwrap();
        h.sync();
        for m in h.all() {
            let listed: Vec<(String, Option<String>)> = m.list_team().into_iter().map(|t| (t.id, t.home)).collect();
            assert_eq!(listed, [(mira.id.clone(), Some("book".to_string()))]);
        }
    }

    /// X127, the first write: the MacBook lets Mira go while its team is
    /// not synced, and the switch reaches it from its link while the
    /// let-go is under way, between the check of team sync and the
    /// let-go's write. The let-go is final on every host: none lists her,
    /// then or after every host takes the team from the log again. Before,
    /// the switch's first write put her on the log as she still was, and
    /// every host listed her.
    #[tokio::test]
    async fn a_let_go_under_way_as_the_switch_reaches_its_host_is_final_on_every_host() {
        let h = hosts().await;
        let mira = hire(&h.book, "Mira");
        h.mini.set_team_sync(&ws(&h.mini), true).unwrap();
        let switch = switch_reaches_book_during(&h, crate::session::LocalWrite::LetGo);
        h.book.let_go_teammate(&mira.id).unwrap();
        switch.lock().unwrap().take().expect("the switch came during the let-go").join().unwrap();
        h.sync();
        for m in h.all() {
            assert_eq!(m.list_team().into_iter().map(|t| t.id).collect::<Vec<_>>(), Vec::<String>::new());
        }
        for m in h.all() {
            m.sync_team();
        }
        h.sync();
        for m in h.all() {
            assert_eq!(m.list_team().into_iter().map(|t| t.id).collect::<Vec<_>>(), Vec::<String>::new());
        }
    }

    /// X127, the first write: the MacBook edits Mira, whose chat runs
    /// there, while its team is not synced, and the switch reaches it from
    /// its link while the edit is under way, between the check of team
    /// sync and the edit's write. The edit is on the log and every host
    /// lists it. Her MEMORY.md on her home keeps its text, and no host
    /// holds an empty one. Before, the switch's first write put her on the
    /// log as she was before the edit, and the edit stayed on the MacBook.
    #[tokio::test]
    async fn an_edit_under_way_as_the_switch_reaches_its_host_goes_on_the_log() {
        let h = hosts().await;
        let bin = Path::new("/opt/moonlet");
        let mira = hire(&h.book, "Mira");
        put(&h.book, &format!("{}/memory/MEMORY.md", mira.id), "- Prefers short PRs.\n");
        h.book.teammate_chat(&mira.id, bin).unwrap();
        wait_until("its agent starts", || starts(&h.book, &mira.id).len() == 1).await;
        h.mini.set_team_sync(&ws(&h.mini), true).unwrap();
        let switch = switch_reaches_book_during(&h, crate::session::LocalWrite::Edit);
        // Its chat's restart meets the switch, which stops the chat until
        // the central host confirms her home: either way the edit is saved.
        let _ = h.book.update_teammate(TeamUpdate { id: mira.id.clone(), role: Some("QA lead".into()), connectors: Some(vec!["linear".into()]), ..Default::default() }, bin);
        switch.lock().unwrap().take().expect("the switch came during the edit").join().unwrap();
        h.sync();
        for m in h.all() {
            let listed: Vec<(String, String, Vec<String>, Option<String>)> = m.list_team().into_iter().map(|t| (t.id, t.role, t.connectors, t.home)).collect();
            assert_eq!(listed, [(mira.id.clone(), "QA lead".to_string(), vec!["linear".to_string()], Some("book".to_string()))]);
        }
        assert_eq!(read(&h.book, &format!("{}/memory/MEMORY.md", mira.id)).as_deref(), Some("- Prefers short PRs.\n"));
        for m in h.all() {
            assert_ne!(read(m, &format!("{}/memory/MEMORY.md", mira.id)).as_deref(), Some(""), "an empty MEMORY.md");
        }
    }

    /// Brings the switch the central host turned on to the MacBook, on a
    /// thread of its own, during the MacBook's next `write`, between its
    /// check of team sync and its write: taken in at once, unless the
    /// write holds it back until it is done. Gives the thread.
    fn switch_reaches_book_during(h: &Hosts, write: crate::session::LocalWrite) -> Arc<Mutex<Option<std::thread::JoinHandle<()>>>> {
        let switch: Arc<Mutex<Option<std::thread::JoinHandle<()>>>> = Arc::default();
        let (book, mini, held) = (h.book.clone(), h.mini.clone(), switch.clone());
        // A chat it stops ends on the test's runtime, as on the daemon's.
        let runtime = tokio::runtime::Handle::current();
        crate::session::between_check_and_write_runs(write, &ws(&h.book), move || {
            let comes = std::thread::spawn(move || {
                let _on = runtime.enter();
                book.apply_account(mini.account_changes_for(&book.account_version()));
            });
            let until = std::time::Instant::now() + std::time::Duration::from_millis(500);
            while !comes.is_finished() && std::time::Instant::now() < until {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            *held.lock().unwrap() = Some(comes);
        });
        switch
    }

    /// Three at night three days on, in UTC, with its day and the day before.
    fn night() -> (u64, String, String) {
        let three = (crate::account::now_ms() / 86_400_000 + 3) * 86_400_000 + 3 * 3_600_000;
        (three, crate::routines::day(three, 0), crate::routines::day(three - 86_400_000, 0))
    }

    fn put(m: &SessionManager, rel: &str, text: &str) {
        let file = m.team_root().join(rel);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
    }

    fn read(m: &SessionManager, rel: &str) -> Option<String> {
        std::fs::read_to_string(m.team_root().join(rel)).ok()
    }

    /// X127: with team sync on, the night's `TEAM.md` and copies are the
    /// central host's: it rebuilds `TEAM.md` from every teammate's synced
    /// log of the day before, homes elsewhere included, keeps the night's
    /// copy of `TEAM.md` and of each `MEMORY.md` it has, and asks no
    /// teammate to update its notes: that is each home's.
    #[tokio::test]
    async fn with_team_sync_on_the_central_host_rebuilds_team_md_from_every_members_logs_and_keeps_the_copies() {
        let h = hosts().await;
        h.mini.set_cli(Path::new("/opt/moonlet"));
        let (noa, ava) = (hire(&h.book, "Noa"), hire(&h.air, "Ava"));
        let ws = ws(&h.mini);
        h.mini.set_team_sync(&ws, true).unwrap();
        h.sync();
        let (three, today, yesterday) = night();
        // As the team folder brought them from each home.
        put(&h.mini, &format!(".shared/{ws}/TEAM.md"), "# Team\n");
        put(&h.mini, &format!("{}/memory/MEMORY.md", noa.id), "Noa's notes.\n");
        put(&h.mini, &format!("{}/memory/log/{yesterday}.md", noa.id), "Shipped ACME-187.\nTEAM: Staging is staging.acme.test\n");
        put(&h.mini, &format!("{}/memory/log/{yesterday}.md", ava.id), "TEAM: Deploys need two reviews\n");
        assert_eq!(h.mini.run_nightly(three, 0), 0, "no teammate runs here");
        assert_eq!(read(&h.mini, &format!(".shared/{ws}/TEAM.md")).as_deref(), Some("# Team\n- Staging is staging.acme.test (from Noa)\n- Deploys need two reviews (from Ava)\n"));
        assert_eq!(read(&h.mini, &format!(".shared/{ws}/history/{today}/TEAM.md")).as_deref(), Some("# Team\n"));
        assert_eq!(read(&h.mini, &format!("{}/memory/history/{today}/MEMORY.md", noa.id)).as_deref(), Some("Noa's notes.\n"));
        assert_eq!(read(&h.mini, &format!("{}/memory/MEMORY.md", ava.id)), None, "no MEMORY.md made for a teammate homed elsewhere");
        assert_eq!(read(&h.mini, &format!("{}/memory/history/{today}/MEMORY.md", ava.id)), None, "nor a copy of none");
        assert_eq!(h.mini.team.get(&noa.id).unwrap().chat, None);
    }

    /// X127: with team sync on, a member keeps no history and rebuilds no
    /// `TEAM.md`, at night or on an edit or a night put back; the home
    /// still asks its teammate to update its notes from its log.
    #[tokio::test]
    async fn with_team_sync_on_a_member_makes_no_history_and_its_teammate_is_still_asked_for_its_notes() {
        let h = hosts().await;
        h.book.set_cli(Path::new("/opt/moonlet"));
        let noa = hire(&h.book, "Noa");
        let ws = ws(&h.book);
        h.mini.set_team_sync(&ws, true).unwrap();
        h.sync();
        let (three, today, yesterday) = night();
        put(&h.book, &format!(".shared/{ws}/TEAM.md"), "# Team\n");
        put(&h.book, &format!("{}/memory/MEMORY.md", noa.id), "Noa's notes.\n");
        put(&h.book, &format!("{}/memory/log/{yesterday}.md", noa.id), "TEAM: Staging is staging.acme.test\n");
        assert_eq!(h.book.run_nightly(three, 0), 1, "Noa is asked on its home");
        assert!(h.book.team.get(&noa.id).unwrap().chat.is_some());
        assert_eq!(read(&h.book, &format!(".shared/{ws}/TEAM.md")).as_deref(), Some("# Team\n"), "TEAM.md is the central host's to rebuild");
        assert_eq!(read(&h.book, &format!("{}/memory/history/{today}/MEMORY.md", noa.id)), None);
        // The user's edit of TEAM.md, and a night put back, keep no copy.
        h.book.team_memory_write(&noa.id, "TEAM.md", "# Team\n- Mine (from you)\n", None).unwrap();
        put(&h.book, &format!("{}/memory/history/2026-12-01/MEMORY.md", noa.id), "Older notes.\n");
        h.book.team_memory_restore(&noa.id, "2026-12-01").unwrap();
        assert_eq!(read(&h.book, &format!("{}/memory/MEMORY.md", noa.id)).as_deref(), Some("Older notes.\n"));
        let history = |rel: &str| std::fs::read_dir(h.book.team_root().join(rel)).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect::<Vec<_>>();
        assert_eq!(history(&format!(".shared/{ws}/history")), Vec::<String>::new());
        assert_eq!(history(&format!("{}/memory/history", noa.id)), ["2026-12-01"]);
    }

    /// X127: a teammate let go on any host is gone from the team folder's
    /// authors on every host, so its folder stops syncing, and stays on
    /// each host's disk.
    #[tokio::test]
    async fn a_teammate_let_go_on_a_member_is_one_whose_folder_no_longer_syncs_on_every_host() {
        let h = hosts().await;
        let noa = hire(&h.book, "Noa");
        h.mini.set_team_sync(&ws(&h.mini), true).unwrap();
        h.sync();
        h.book.team_memory_write(&noa.id, "MEMORY.md", "- Prefers short PRs.\n", None).unwrap();
        h.air.let_go_teammate(&noa.id).unwrap();
        h.sync();
        for m in h.all() {
            assert_eq!(m.folder_authors().gone, BTreeSet::from([noa.id.clone()]));
        }
        let kept = std::fs::read_to_string(h.book.team_root().join(&noa.id).join("memory/MEMORY.md")).ok();
        assert_eq!(kept.as_deref(), Some("- Prefers short PRs.\n"), "its folder stays");
    }

    /// X133: a teammate with no `MEMORY.md` yet, as with team sync on: its
    /// Memory tab reads it as empty text and makes no file, a save from
    /// that empty text makes it, and a missing note is still an error.
    #[tokio::test]
    async fn a_missing_memory_md_reads_as_empty_without_a_file_and_a_save_from_empty_makes_it() {
        let h = hosts().await;
        let noa = hire(&h.book, "Noa");
        h.mini.set_team_sync(&ws(&h.mini), true).unwrap();
        h.sync();
        let memory = h.book.team_root().join(&noa.id).join("memory/MEMORY.md");
        h.book.team_memory(&noa.id).unwrap();
        assert_eq!(h.book.team_memory_read(&noa.id, "MEMORY.md").unwrap(), "");
        assert!(!memory.exists(), "the read makes no file");
        let e = h.book.team_memory_read(&noa.id, "notes/missing.md").unwrap_err();
        assert_eq!(e.to_string(), "no memory file notes/missing.md");
        h.book.team_memory_write(&noa.id, "MEMORY.md", "- Prefers short PRs.\n", Some("")).unwrap();
        assert_eq!(std::fs::read_to_string(&memory).unwrap(), "- Prefers short PRs.\n");
    }

    /// X127: with team sync on, a teammate's memory listed on any host,
    /// its home included, makes its folders there but no empty
    /// `MEMORY.md`: one made as a round takes another host's text would be
    /// offered as an edit over it. The teammate writes it when it has
    /// something, and its prompt shows no `MEMORY.md` until then.
    #[tokio::test]
    async fn with_team_sync_on_no_host_makes_an_empty_memory_md_its_home_included() {
        let h = hosts().await;
        let noa = hire(&h.book, "Noa");
        h.mini.set_team_sync(&ws(&h.mini), true).unwrap();
        h.sync();
        let memory = |m: &SessionManager| m.team_root().join(&noa.id).join("memory/MEMORY.md");
        for (m, host) in [(&h.air, "the Air"), (&h.book, "its home")] {
            m.team_memory(&noa.id).unwrap();
            assert!(m.team_root().join(&noa.id).join("memory/log").is_dir(), "{host}");
            assert!(!memory(m).exists(), "no MEMORY.md on {host}");
        }
        let prompt = crate::team_memory::prompt_section(&h.book.team_root().join(&noa.id), None, "2026-12-21", "2026-12-20");
        assert!(!prompt.contains("MEMORY.md:") && !prompt.contains("cannot be read"), "{prompt}");
    }

    /// X127: with team sync on, a teammate's Memory tab lists what its
    /// folder keeps on this host and does not sync: a name that is not
    /// ASCII, a day log past 90 days, an agent's folder.
    #[tokio::test]
    async fn a_teammates_memory_lists_the_files_its_folder_keeps_on_this_host() {
        let h = hosts().await;
        let noa = hire(&h.book, "Noa");
        let dir = h.book.team_root().join(&noa.id);
        let write = |rel: &str| {
            let file = dir.join(rel);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, "x\n").unwrap();
        };
        write("notes/caf\u{e9}.md");
        write("notes/plan.md");
        write("memory/log/2020-01-01.md");
        write(".claude/settings.json");
        assert_eq!(h.book.team_memory(&noa.id).unwrap().not_synced, Vec::<String>::new(), "team sync off: no file goes, none is listed");
        h.mini.set_team_sync(&ws(&h.mini), true).unwrap();
        h.sync();
        assert_eq!(h.book.team_memory(&noa.id).unwrap().not_synced, [".claude/", "memory/log/2020-01-01.md", "notes/caf\u{e9}.md"]);
    }

    /// X127: with team sync on, a teammate whose `MEMORY.md` starts with
    /// the sync's marker line is listed with a version set aside, on every
    /// host that has the line, until the line is deleted.
    #[tokio::test]
    async fn a_teammate_whose_memory_md_has_a_version_set_aside_is_listed_so() {
        let h = hosts().await;
        let noa = hire(&h.book, "Noa");
        let memory = h.book.team_root().join(&noa.id).join("memory/MEMORY.md");
        std::fs::create_dir_all(memory.parent().unwrap()).unwrap();
        let marked = "> **Changed on two hosts.** The other version is in `conflicts/0123456789abcdef.md` in this teammate's folder. Keep what you want from it here, then delete this line.\nDeploys go out on Tuesdays.\n";
        std::fs::write(&memory, marked).unwrap();
        let listed = |m: &SessionManager| m.list_team().into_iter().find(|t| t.id == noa.id).unwrap().memory_set_aside;
        assert!(!listed(&h.book), "team sync off: nothing is set aside by the sync");
        h.mini.set_team_sync(&ws(&h.mini), true).unwrap();
        h.sync();
        assert!(listed(&h.book));
        std::fs::write(&memory, "Deploys go out on Tuesdays.\n").unwrap();
        assert!(!listed(&h.book));
    }

    fn routine(name: &str, at: &str) -> moonlet_proto::types::Routine {
        moonlet_proto::types::Routine {
            id: String::new(),
            name: name.into(),
            on: true,
            when: moonlet_proto::types::RoutineWhen::Schedule { at: at.into() },
            text: "Post the board.".into(),
            working_days: false,
            since: 0,
            last_ran: None,
        }
    }

    /// X132: routines kept before Step 2 are numbered `r<n>` on each host,
    /// so two hosts can hold the same id: the first write gives them ids
    /// of their own. When one last ran stays on its host.
    #[tokio::test]
    async fn routines_numbered_on_each_host_get_ids_of_their_own_on_the_first_write() {
        let h = hosts().await;
        let bin = Path::new("/opt/moonlet");
        let mira = hire(&h.mini, "Mira");
        let noa = hire(&h.book, "Noa");
        for (m, t) in [(&h.mini, &mira), (&h.book, &noa)] {
            m.update_teammate(TeamUpdate { id: t.id.clone(), routines: Some(vec![routine("Stand-up", "9:00")]), ..Default::default() }, bin).unwrap();
            assert_eq!(m.list_team()[0].routines[0].id, "r1");
        }
        h.mini.team.routine_ran(&mira.id, "r1", 1_234).unwrap();
        let since = h.mini.list_team()[0].routines[0].since;
        h.mini.set_team_sync(&ws(&h.mini), true).unwrap();
        h.sync();
        let ids: Vec<String> = h.air.list_team().iter().map(|t| t.routines[0].id.clone()).collect();
        assert!(ids.iter().all(|id| id != "r1") && ids[0] != ids[1], "{ids:?}");
        for m in h.all() {
            let team = m.list_team();
            let r = &team[0].routines[0];
            assert_eq!((r.id.as_str(), r.name.as_str(), r.since), (ids[0].as_str(), "Stand-up", since));
            assert_eq!(r.when, moonlet_proto::types::RoutineWhen::Schedule { at: "9:00".into() });
            assert_eq!(r.last_ran, if Arc::ptr_eq(m, &h.mini) { Some(1_234) } else { None });
        }
    }

    /// X127: a teammate's projects go on the log by identity key and come
    /// back as each host's own project with that key; a key a host has no
    /// project for is dropped there, and counted as a project it cannot
    /// reach there (`projects_elsewhere`, 6b). A project without a first commit has
    /// no key, so the first write drops it, on its own host too.
    #[tokio::test]
    async fn projects_go_by_identity_key_and_come_back_as_each_hosts_own() {
        let h = hosts().await;
        let repo = crate::git::tests::repo().await;
        let shop = |m: &Arc<SessionManager>| {
            let m = m.clone();
            let path = repo.path().display().to_string();
            async move { m.add_project(&path).await.unwrap() }
        };
        let (on_mini, on_book) = (shop(&h.mini).await, shop(&h.book).await);
        assert_ne!(on_mini.id, on_book.id);
        let fresh = tempfile::tempdir().unwrap();
        assert!(std::process::Command::new("git").args(["init", "-q"]).current_dir(fresh.path()).status().unwrap().success());
        let fresh = h.mini.add_project(&fresh.path().display().to_string()).await.unwrap();
        let mira = h
            .mini
            .hire_teammate(TeamHire { workspace: ws(&h.mini), name: "Mira".into(), role: "Reviewer".into(), project_ids: vec![on_mini.id.clone(), fresh.id.clone()], ..Default::default() })
            .unwrap();
        assert_eq!(mira.project_ids.len(), 2);
        h.mini.set_team_sync(&ws(&h.mini), true).unwrap();
        h.sync();
        let projects = |m: &SessionManager| {
            let t = m.list_team().into_iter().find(|t| t.id == mira.id).unwrap();
            (t.project_ids, t.all_projects, t.projects_elsewhere)
        };
        assert_eq!(projects(&h.mini), (vec![on_mini.id.clone()], false, 0));
        assert_eq!(projects(&h.book), (vec![on_book.id.clone()], false, 0));
        assert_eq!(projects(&h.air), (vec![], false, 1), "the Air says it has one of them not");
        assert_eq!(h.air.team_on_log().teammates[0].access.projects.len(), 1, "the key stays on the log");
    }

    /// X127: what stays on each host stays when the team is read from the
    /// log again: the teammate's token, its write folders, its chat, when
    /// each routine last ran and what it spent today. Other hosts have
    /// none of it.
    #[tokio::test]
    async fn the_roster_from_the_log_keeps_what_stays_on_each_host() {
        let h = hosts().await;
        let bin = Path::new("/opt/moonlet");
        let mira = hire(&h.mini, "Mira");
        let notes = tempfile::tempdir().unwrap();
        let dir = notes.path().canonicalize().unwrap().display().to_string();
        let routines = Some(vec![routine("Stand-up", "9:00")]);
        h.mini.update_teammate(TeamUpdate { id: mira.id.clone(), write_dirs: Some(vec![dir.clone()]), routines, ..Default::default() }, bin).unwrap();
        let chat = h.mini.teammate_chat(&mira.id, bin).unwrap();
        let token = h.mini.team.token(&mira.id).unwrap();
        h.mini.team.routine_ran(&mira.id, "r1", 1_234).unwrap();
        h.mini.team.spend_read(&mira.id, &crate::team::today(), &[("chat".into(), 2.5)]).unwrap();
        h.mini.set_team_sync(&ws(&h.mini), true).unwrap();
        h.sync();
        let edit = serde_json::json!({ "instructions": "Review every PR." });
        h.air.update_teammate_on_log(&mira.id, edit.as_object().unwrap()).unwrap();
        h.sync();
        let on_mini = h.mini.list_team().remove(0);
        assert_eq!(on_mini.instructions, "Review every PR.");
        assert_eq!((on_mini.write_dirs, on_mini.chat, on_mini.routines[0].last_ran, on_mini.spent_today), (vec![dir], Some(chat), Some(1_234), 2.5));
        assert!(h.mini.team.holds_token(&mira.id, &token));
        let on_book = h.book.list_team().remove(0);
        assert_eq!(on_book.instructions, "Review every PR.");
        assert_eq!((on_book.write_dirs, on_book.chat, on_book.routines[0].last_ran, on_book.spent_today), (vec![], None, None, 0.0));
        assert!(!h.book.team.holds_token(&mira.id, &token));
    }

    /// X131, X127: two hosts that each set whom a teammate reports to can
    /// make a circle, both edits kept. Every host breaks it the same way:
    /// the older teammate of the circle reports to the user.
    #[tokio::test]
    async fn a_circle_of_reports_made_on_two_hosts_is_broken_at_its_oldest_teammate() {
        let h = hosts().await;
        let mira = hire(&h.mini, "Mira");
        let noa = hire(&h.book, "Noa");
        h.mini.set_team_sync(&ws(&h.mini), true).unwrap();
        h.sync();
        let boss = |id: &str| serde_json::json!({ "reports_to": id }).as_object().unwrap().clone();
        h.mini.update_teammate_on_log(&mira.id, &boss(&noa.id)).unwrap();
        h.book.update_teammate_on_log(&noa.id, &boss(&mira.id)).unwrap();
        h.sync();
        let listed = h.air.list_team();
        let (older, younger) = (&listed[0], &listed[1]);
        for m in h.all() {
            let reports: Vec<(String, Option<String>)> = m.list_team().into_iter().map(|t| (t.id, t.reports_to)).collect();
            assert_eq!(reports, [(older.id.clone(), None), (younger.id.clone(), Some(older.id.clone()))]);
        }
    }

    /// Teammate `id`'s day log of `day` on host `m`, as its agent writes it.
    fn logged(m: &SessionManager, id: &str, day: &str, text: &str) {
        m.team_memory(id).unwrap();
        std::fs::write(m.team_root().join(id).join("memory/log").join(format!("{day}.md")), text).unwrap();
    }

    /// X127: with team sync on, a teammate runs only on its home. Another
    /// host lists it, but starts no chat for it, runs none of its routines
    /// and no nightly pass, and refuses a teammate's ask to it, saying where
    /// it runs.
    #[tokio::test]
    async fn a_host_that_is_not_the_home_starts_no_chat_runs_no_routine_or_night_and_refuses_an_ask() {
        let h = hosts().await;
        let bin = Path::new("/opt/moonlet");
        for m in h.all() {
            m.set_cli(bin);
        }
        let mira = hire(&h.mini, "Mira");
        h.mini.update_teammate(TeamUpdate { id: mira.id.clone(), routines: Some(vec![routine("Stand-up", "9:00")]), ..Default::default() }, bin).unwrap();
        let noa = hire(&h.book, "Noa");
        h.mini.set_team_sync(&ws(&h.mini), true).unwrap();
        h.sync();

        assert_eq!(h.book.teammate_chat(&mira.id, bin).unwrap_err().to_string(), "Mira runs on Studio mini");
        assert_eq!(h.book.list_team()[0].chat, None);

        // 9:00 and 3:00 three days on, in UTC.
        let day = (now_ms() / 86_400_000 + 3) * 86_400_000;
        let (nine, three) = (day + 9 * 3_600_000, day + 3 * 3_600_000);
        assert_eq!(h.book.run_due_routines(nine, 0), 0);
        assert_eq!(h.mini.run_due_routines(nine, 0), 1);

        let (today, yesterday) = (crate::routines::day(three, 0), crate::routines::day(three - 86_400_000, 0));
        for m in [&h.mini, &h.book] {
            logged(m, &mira.id, &yesterday, "Shipped ACME-187.\nTEAM: Staging is staging.acme.test\n");
        }
        assert_eq!(h.book.run_nightly(three, 0), 0);
        assert!(!h.book.team_root().join(&mira.id).join("memory/history").join(&today).exists(), "no night copy where it does not run");
        assert_eq!(h.book.team_memory_read(&noa.id, "TEAM.md").unwrap(), "", "nor its TEAM: lines");
        assert_eq!(h.mini.run_nightly(three, 0), 1);

        let from = h.book.teammate_chat(&noa.id, bin).unwrap();
        let token = h.book.team.token(&noa.id).unwrap();
        assert_eq!(h.book.team_ask(from, &token, "Mira", "Review ACME-187", bin).unwrap_err().to_string(), "Mira runs on Studio mini");
        assert_eq!(h.book.team_asks(), []);
    }

    /// X133, X127: a central host off for days goes through its night at
    /// its start, before the logs its members wrote meanwhile have come, and
    /// adds their `TEAM:` lines the night after they came.
    #[tokio::test]
    async fn the_central_host_adds_team_lines_of_logs_that_came_after_its_night() {
        let h = hosts().await;
        let noa = hire(&h.book, "Noa");
        let ws = ws(&h.mini);
        h.mini.set_team_sync(&ws, true).unwrap();
        h.sync();
        let (three, _, yesterday) = night();
        h.mini.run_nightly(three - 3 * 86_400_000, 0);
        h.mini.run_nightly(three + 6 * 3_600_000, 0);
        put(&h.mini, &format!("{}/memory/log/{yesterday}.md", noa.id), "TEAM: Staging is staging.acme.test\n");
        h.mini.run_nightly(three + 86_400_000, 0);
        assert_eq!(read(&h.mini, &format!(".shared/{ws}/TEAM.md")).as_deref(), Some("- Staging is staging.acme.test (from Noa)\n"));
    }

    /// X133, X127: a teammate asked for its notes at three on one Mac and
    /// moved to another that day is not asked for them again there.
    #[tokio::test]
    async fn a_teammate_moved_after_its_night_is_not_asked_again_on_its_new_home() {
        let h = hosts().await;
        for m in h.all() {
            m.set_cli(Path::new("/opt/moonlet"));
        }
        let noa = hire(&h.book, "Noa");
        h.mini.set_team_sync(&ws(&h.mini), true).unwrap();
        h.sync();
        let (three, today, yesterday) = night();
        for m in [&h.book, &h.air] {
            logged(m, &noa.id, &yesterday, "Shipped ACME-187.\n");
        }
        assert_eq!((h.book.run_nightly(three, 0), h.air.run_nightly(three, 0)), (1, 0));
        let epoch = h.mini.team.get(&noa.id).unwrap().home_epoch;
        h.mini.move_teammate_home(&noa.id, "air", epoch).unwrap();
        h.sync();
        confirm(&h.air, &noa.id, epoch + 1).unwrap();
        h.sync();
        assert_eq!(h.air.run_nightly(three + 6 * 3_600_000, 0), 0, "asked at three on the MacBook");
        logged(&h.air, &noa.id, &today, "Shipped ACME-188.\n");
        assert_eq!(h.air.run_nightly(three + 86_400_000, 0), 1, "the next night is its new home's");
    }

    /// A change host `m` writes into its own log by itself, not through a
    /// setter, as a member that breaks the rules would.
    fn written_by_itself(m: &SessionManager, kind: &str, id: &str, field: &str, value: serde_json::Value) {
        let (name, count) = m.own_log().unwrap();
        m.apply_account(vec![Change {
            stamp: moonlet_proto::types::Stamp { ms: now_ms(), n: 0, member: name },
            seq: count + 1,
            kind: kind.into(),
            id: id.into(),
            op: moonlet_proto::types::ChangeOp::Set { field: field.into(), value },
        }]);
    }

    /// X127: a teammate hired on a member runs nowhere, that member
    /// included, until the central host confirms its home: its chat and
    /// its routines wait, and it says it waits for the central host. Once
    /// confirmed, it runs on the host that hired it.
    #[tokio::test]
    async fn a_teammate_runs_nowhere_until_the_central_host_confirms_its_home() {
        let h = hosts().await;
        let bin = Path::new("/opt/moonlet");
        h.mini.set_team_sync(&ws(&h.mini), true).unwrap();
        h.sync();
        let mira = hire(&h.book, "Mira");
        h.book.update_teammate(TeamUpdate { id: mira.id.clone(), routines: Some(vec![routine("Stand-up", "9:00")]), ..Default::default() }, bin).unwrap();
        h.book.set_cli(bin);
        let t = h.book.list_team().remove(0);
        assert_eq!((t.home, t.home_wait, t.runs_here), (None, Some(HomeWait::Central), false));
        assert_eq!(h.book.teammate_chat(&mira.id, bin).unwrap_err().to_string(), "Mira waits for the central host to confirm its home");
        let nine = (now_ms() / 86_400_000 + 3) * 86_400_000 + 9 * 3_600_000;
        assert_eq!(h.book.run_due_routines(nine, 0), 0);
        h.sync();
        let t = h.book.list_team().remove(0);
        assert_eq!((t.home.as_deref(), t.home_epoch, t.home_wait, t.runs_here), (Some("book"), 1, None, true));
        assert_eq!(h.book.run_due_routines(nine, 0), 1);
    }

    /// X127: two claims to a teammate's first home that reach the central
    /// host together confirm neither; every host says two hosts claim it,
    /// and it runs nowhere.
    #[tokio::test]
    async fn a_teammate_two_hosts_claim_at_once_runs_nowhere_and_says_so() {
        let h = hosts().await;
        let bin = Path::new("/opt/moonlet");
        h.mini.set_team_sync(&ws(&h.mini), true).unwrap();
        h.sync();
        let mira = hire(&h.book, "Mira");
        written_by_itself(&h.air, "teammate", &mira.id, "hired_at", serde_json::json!(now_ms()));
        written_by_itself(&h.air, "teammate_access", &mira.id, "home", serde_json::json!("air"));
        let mut both = h.book.own_changes_for(&h.mini);
        both.extend(h.air.own_changes_for(&h.mini));
        h.mini.apply_account(both);
        h.sync();
        for m in h.all() {
            m.set_cli(bin);
            let t = m.list_team().remove(0);
            assert_eq!((t.home, t.home_wait, t.runs_here), (None, Some(HomeWait::Claims), false));
            assert_eq!(m.teammate_chat(&mira.id, bin).unwrap_err().to_string(), "two hosts claim Mira: choose its home on the central host");
        }
        // Turned off, only the hosts that claim it keep it.
        switch(&h, false);
        h.sync();
        assert_eq!(h.all().map(|m| m.list_team().len()), [0, 1, 1]);
    }

    /// X127: with team sync on, the team is changed through the log from
    /// any host: a hire is the hiring host's, its plain fields, a pause,
    /// its routines and a let-go are every member's, and what it may reach
    /// and spend, and a resume, are its home's and the central host's.
    /// A name is checked against the whole team.
    #[tokio::test]
    async fn with_team_sync_on_the_team_is_changed_through_the_log_from_any_host() {
        let h = hosts().await;
        let bin = Path::new("/opt/moonlet");
        h.mini.set_team_sync(&ws(&h.mini), true).unwrap();
        h.sync();
        let mira = hire(&h.book, "Mira");
        assert_eq!((mira.home, mira.home_wait), (None, Some(HomeWait::Central)), "until the central host confirms it");
        h.sync();
        for m in h.all() {
            let listed: Vec<(String, Option<String>, Option<String>, bool)> = m.list_team().into_iter().map(|t| (t.id, t.home, t.home_name, t.runs_here)).collect();
            let here = Arc::ptr_eq(m, &h.book);
            assert_eq!(listed, [(mira.id.clone(), Some("book".to_string()), Some("MacBook".to_string()), here)]);
        }

        let edit = TeamUpdate { id: mira.id.clone(), instructions: Some("Review every PR.".into()), paused: Some(true), routines: Some(vec![routine("Stand-up", "9:00")]), ..Default::default() };
        let t = h.air.update_teammate(edit, bin).unwrap();
        assert_eq!((t.instructions.as_str(), t.paused, t.routines.len()), ("Review every PR.", true, 1));
        let e = h.air.update_teammate(TeamUpdate { id: mira.id.clone(), spend_per_day: Some(5.0), ..Default::default() }, bin).unwrap_err();
        assert_eq!(e.to_string(), "only MacBook, Mira's home, or the central host Studio mini changes its spend_per_day");
        let e = h.air.update_teammate(TeamUpdate { id: mira.id.clone(), paused: Some(false), ..Default::default() }, bin).unwrap_err();
        assert_eq!(e.to_string(), "only MacBook, Mira's home, or the central host Studio mini changes its resumed_at");
        h.sync();
        let t = h.book.list_team().remove(0);
        assert_eq!((t.instructions.as_str(), t.paused, t.spend_per_day), ("Review every PR.", true, Some(20.0)));
        assert_eq!((t.routines[0].name.as_str(), t.routines[0].id.len()), ("Stand-up", 12));

        h.book.update_teammate(TeamUpdate { id: mira.id.clone(), paused: Some(false), spend_per_day: Some(5.0), ..Default::default() }, bin).unwrap();
        let noa = hire(&h.air, "Noa");
        h.sync();
        let t = h.air.list_team().remove(0);
        assert_eq!((t.paused, t.spend_per_day), (false, Some(5.0)));
        let e = h.book.update_teammate(TeamUpdate { id: noa.id.clone(), name: Some("mira".into()), ..Default::default() }, bin).unwrap_err();
        assert_eq!(e.to_string(), "mira is already on the team");

        h.air.let_go_teammate(&mira.id).unwrap();
        h.sync();
        for m in h.all() {
            assert_eq!(m.list_team().into_iter().map(|t| t.id).collect::<Vec<_>>(), [noa.id.clone()]);
        }
    }

    /// X127: a teammate's write folders and today's raised limit stay on
    /// its home: another host refuses them, naming the home, and changes
    /// nothing; its home sets them for itself alone.
    #[tokio::test]
    async fn write_folders_and_todays_limit_are_set_on_the_home_alone() {
        let h = hosts().await;
        let bin = Path::new("/opt/moonlet");
        let mira = hire(&h.book, "Mira");
        h.mini.set_team_sync(&ws(&h.mini), true).unwrap();
        h.sync();
        let notes = tempfile::tempdir().unwrap();
        let dir = notes.path().canonicalize().unwrap().display().to_string();
        let both = TeamUpdate { id: mira.id.clone(), instructions: Some("Review every PR.".into()), write_dirs: Some(vec![dir.clone()]), ..Default::default() };
        let e = h.air.update_teammate(both, bin).unwrap_err();
        assert_eq!(e.to_string(), "Mira's write folders are set on its home, MacBook");
        let e = h.mini.update_teammate(TeamUpdate { id: mira.id.clone(), raise_today: Some(30.0), ..Default::default() }, bin).unwrap_err();
        assert_eq!(e.to_string(), "Mira's limit for today is raised on its home, MacBook");
        h.sync();
        assert_eq!(h.book.list_team()[0].instructions, "");

        let t = h.book.update_teammate(TeamUpdate { id: mira.id.clone(), write_dirs: Some(vec![dir.clone()]), raise_today: Some(30.0), ..Default::default() }, bin).unwrap();
        assert_eq!((t.write_dirs, t.limit_today), (vec![dir], Some(30.0)));
        h.sync();
        let t = h.air.list_team().remove(0);
        assert_eq!((t.write_dirs, t.limit_today), (vec![], Some(20.0)));
    }

    /// X127: with team sync on, a teammate's projects go on the log by
    /// identity key, so a project without a first commit, which has none,
    /// is refused, with what to do.
    #[tokio::test]
    async fn a_project_without_a_first_commit_is_refused_for_a_synced_teammate() {
        let h = hosts().await;
        h.mini.set_team_sync(&ws(&h.mini), true).unwrap();
        h.sync();
        let fresh = tempfile::tempdir().unwrap();
        assert!(std::process::Command::new("git").args(["init", "-q"]).current_dir(fresh.path()).status().unwrap().success());
        let fresh = h.mini.add_project(&fresh.path().display().to_string()).await.unwrap();
        let e = h
            .mini
            .hire_teammate(TeamHire { workspace: ws(&h.mini), name: "Mira".into(), role: "Reviewer".into(), project_ids: vec![fresh.id.clone()], ..Default::default() })
            .unwrap_err();
        assert_eq!(e.to_string(), format!("{} has no first commit yet: give the teammate every project, or commit first", fresh.name));
        assert_eq!(h.mini.list_team(), []);
    }

    /// X127: turning team sync off leaves each host, as its own again, the
    /// teammates it is the home of, which it changes as before; the others
    /// are no longer listed there.
    #[tokio::test]
    async fn turning_team_sync_off_leaves_each_host_the_teammates_it_is_the_home_of() {
        let h = hosts().await;
        let bin = Path::new("/opt/moonlet");
        let mira = hire(&h.mini, "Mira");
        let noa = hire(&h.book, "Noa");
        h.mini.set_team_sync(&ws(&h.mini), true).unwrap();
        h.sync();
        assert_eq!(h.air.list_team().len(), 2);
        h.mini.set_team_sync(&ws(&h.mini), false).unwrap();
        h.sync();
        let listed = |m: &SessionManager| m.list_team().into_iter().map(|t| (t.id, t.home, t.runs_here)).collect::<Vec<_>>();
        assert_eq!(listed(&h.mini), [(mira.id.clone(), None, true)]);
        assert_eq!(listed(&h.book), [(noa.id.clone(), None, true)]);
        assert_eq!(listed(&h.air), []);
        h.mini.update_teammate(TeamUpdate { id: mira.id.clone(), instructions: Some("Review every PR.".into()), ..Default::default() }, bin).unwrap();
        assert_eq!(h.mini.list_team()[0].instructions, "Review every PR.");
    }

    /// X127: a let go that reaches the teammate's home together with team
    /// sync turned off counts there too: its chats end, it leaves its
    /// channels and is not kept.
    #[tokio::test]
    async fn a_teammate_let_go_before_team_sync_turned_off_is_not_kept_by_its_home() {
        let (h, mira, _chat, _chats) = running_on_book().await;
        let c = channel_of(&h.book, &mira).await;
        post(&h.book, &c.id, "@Mira build it");
        assert_eq!(titles(&h.book).len(), 2);
        h.mini.let_go_on_log(&mira.id).unwrap();
        h.mini.set_team_sync(&ws(&h.mini), false).unwrap();
        h.sync();
        for m in h.all() {
            assert_eq!(m.list_team(), []);
        }
        assert_eq!(titles(&h.book), Vec::<String>::new());
        assert_eq!(h.book.channel(&c.id).unwrap().teammates, Vec::<String>::new());
    }

    /// X127: a home that moved before team sync turned off is the new one on
    /// both hosts, though they hear of both at once: the old home keeps
    /// nothing, and the new one has the teammate, which waits there for the
    /// user's confirmation as with team sync on, over a restart too.
    #[tokio::test]
    async fn a_home_moved_before_team_sync_turned_off_is_kept_by_the_new_home_alone_and_waits_there() {
        let (h, mira, _chat, _chats) = running_on_book().await;
        let bin = Path::new("/opt/moonlet");
        h.mini.move_home(&mira.id, "air", 1).unwrap();
        h.mini.set_team_sync(&ws(&h.mini), false).unwrap();
        h.sync();
        assert_eq!((h.book.list_team(), titles(&h.book)), (vec![], vec![]));
        let waits = |m: &SessionManager| m.list_team().into_iter().map(|t| (t.id, t.home_epoch, t.home_wait, t.runs_here)).collect::<Vec<_>>();
        assert_eq!(waits(&h.air), [(mira.id.clone(), 2, Some(HomeWait::Confirm), false)]);
        assert_eq!(h.air.teammate_chat(&mira.id, bin).unwrap_err().to_string(), "Mira waits for your confirmation on this Mac");
        assert_eq!(h.air.team.set_chat(&mira.id, Some(7)).unwrap_err().to_string(), "Mira does not run on this host");
        let again = SessionManager::load(h._homes[2].path().join("state.json"), h._homes[2].path().join("worktrees"), TerminalManager::new(h._homes[2].path().join("t.sock"), Default::default()));
        assert_eq!(waits(&again), [(mira.id.clone(), 2, Some(HomeWait::Confirm), false)]);

        assert!(confirm(&h.air, &mira.id, 1).unwrap_err().is::<crate::team::StaleHome>());
        let t = confirm(&h.air, &mira.id, 2).unwrap();
        assert_eq!((t.home, t.home_epoch, t.home_wait, t.runs_here), (None, 0, None, true));
        h.air.teammate_chat(&mira.id, bin).unwrap();
        assert_eq!(titles(&h.air), ["Mira"]);
    }

    /// X127: a confirmation that cannot be saved counts for nothing, with
    /// team sync on or off: the teammate waits on, and the user can confirm
    /// again.
    #[tokio::test]
    async fn a_confirmation_that_cannot_be_saved_leaves_the_teammate_waiting_to_be_confirmed_again() {
        for on in [true, false] {
            let (h, mira, _chat, _chats) = running_on_book().await;
            h.mini.move_home(&mira.id, "air", 1).unwrap();
            h.mini.set_team_sync(&ws(&h.mini), on).unwrap();
            h.sync();
            let team = h._homes[2].path().join("team.json");
            std::fs::rename(&team, team.with_extension("aside")).unwrap();
            std::fs::create_dir_all(team.join("in-the-way")).unwrap();
            assert!(confirm(&h.air, &mira.id, 2).is_err());
            std::fs::remove_dir_all(&team).unwrap();
            std::fs::rename(team.with_extension("aside"), &team).unwrap();
            h.air.sync_team();
            let t = h.air.list_team().remove(0);
            assert_eq!((t.home_epoch, t.home_wait, t.runs_here), (2, Some(HomeWait::Confirm), false), "team sync on: {on}");

            let t = confirm(&h.air, &mira.id, 2).unwrap();
            assert_eq!((t.home_wait, t.runs_here), (None, true));
        }
    }

    /// X127: a confirmation still on its way as the home moved away and back
    /// is of the number it was given for: the later home waits on.
    #[tokio::test]
    async fn a_confirmation_of_an_earlier_home_does_not_free_a_later_one() {
        let (h, mira, _chat, _chats) = running_on_book().await;
        for (to, from) in [("air", 1), ("book", 2), ("air", 3)] {
            h.mini.move_home(&mira.id, to, from).unwrap();
        }
        h.mini.set_team_sync(&ws(&h.mini), false).unwrap();
        h.sync();
        let late = h.air.team.confirm_home(&mira.id, 2, &h.air.list_team()[0].home_access());
        let t = h.air.list_team().remove(0);
        assert_eq!((t.home_epoch, t.home_wait, t.runs_here), (4, Some(HomeWait::Confirm), false));
        assert!(late.unwrap_err().is::<crate::team::StaleHome>());
        assert!(confirm(&h.air, &mira.id, 4).unwrap().runs_here);
    }

    /// X127: a teammate whose home the central host had not confirmed as
    /// team sync turned off stays with the host that hired it, and one
    /// confirmed meanwhile with its home.
    #[tokio::test]
    async fn a_teammate_hired_just_before_team_sync_turned_off_stays_with_its_host() {
        let h = hosts().await;
        h.mini.set_team_sync(&ws(&h.mini), true).unwrap();
        h.sync();
        let noa = hire(&h.air, "Noa");
        h.mini.apply_account(h.air.own_changes_for(&h.mini));
        let mira = hire(&h.book, "Mira");
        assert_eq!(h.book.list_team()[0].home_wait, Some(HomeWait::Central));
        h.mini.set_team_sync(&ws(&h.mini), false).unwrap();
        h.sync();
        let listed = |m: &SessionManager| m.list_team().into_iter().map(|t| (t.id, t.home, t.home_wait, t.runs_here)).collect::<Vec<_>>();
        assert_eq!(listed(&h.book), [(mira.id, None, None, true)]);
        assert_eq!(listed(&h.air), [(noa.id, None, None, true)]);
        assert_eq!(listed(&h.mini), []);
    }

    /// X127: what a host changed of the teammates it is the home of while
    /// team sync was off counts once it is on again: their fields, a pause,
    /// their routines and a let-go.
    #[tokio::test]
    async fn edits_made_while_team_sync_was_off_count_when_it_is_on_again() {
        let h = hosts().await;
        let bin = Path::new("/opt/moonlet");
        let mira = hire(&h.mini, "Mira");
        h.mini.update_teammate(TeamUpdate { id: mira.id.clone(), routines: Some(vec![routine("Stand-up", "9:00")]), ..Default::default() }, bin).unwrap();
        let noa = hire(&h.book, "Noa");
        let ivy = hire(&h.book, "Ivy");
        let ws = ws(&h.mini);
        h.mini.set_team_sync(&ws, true).unwrap();
        h.sync();
        h.mini.set_team_sync(&ws, false).unwrap();
        h.sync();

        let mut routines = h.mini.list_team()[0].routines.clone();
        let standup = routines[0].id.clone();
        routines[0].when = moonlet_proto::types::RoutineWhen::Schedule { at: "10:00".into() };
        routines.push(routine("Retro", "16:00"));
        let edit = TeamUpdate { id: mira.id.clone(), instructions: Some("Review every PR.".into()), paused: Some(true), routines: Some(routines), ..Default::default() };
        h.mini.update_teammate(edit, bin).unwrap();
        h.book.let_go_teammate(&ivy.id).unwrap();

        h.mini.set_team_sync(&ws, true).unwrap();
        h.sync();
        for m in h.all() {
            let team = m.list_team();
            assert_eq!(team.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), [mira.id.as_str(), noa.id.as_str()]);
            let t = &team[0];
            assert_eq!((t.instructions.as_str(), t.paused), ("Review every PR.", true));
            let r: Vec<(&str, &moonlet_proto::types::RoutineWhen)> = t.routines.iter().map(|r| (r.name.as_str(), &r.when)).collect();
            assert_eq!(
                r,
                [("Stand-up", &moonlet_proto::types::RoutineWhen::Schedule { at: "10:00".into() }), ("Retro", &moonlet_proto::types::RoutineWhen::Schedule { at: "16:00".into() })]
            );
            assert_eq!(t.routines[0].id, standup);
        }
    }

    fn fields(v: serde_json::Value) -> serde_json::Map<String, serde_json::Value> {
        v.as_object().unwrap().clone()
    }

    /// Turns team sync on or off on the central host.
    fn switch(h: &Hosts, on: bool) {
        h.mini.set_team_sync(&ws(&h.mini), on).unwrap();
    }

    /// A team.json of host `n` that cannot be saved, until it is dropped.
    struct NotSaved(std::path::PathBuf);

    fn not_saved(h: &Hosts, n: usize) -> NotSaved {
        not_saved_in(h._homes[n].path())
    }

    fn not_saved_in(home: &Path) -> NotSaved {
        let team = home.join("team.json");
        // A host with no team yet has none.
        let _ = std::fs::rename(&team, team.with_extension("aside"));
        std::fs::create_dir_all(team.join("in-the-way")).unwrap();
        NotSaved(team)
    }

    impl Drop for NotSaved {
        fn drop(&mut self) {
            std::fs::remove_dir_all(&self.0).unwrap();
            let _ = std::fs::rename(self.0.with_extension("aside"), &self.0);
        }
    }

    /// X127: a routine changed on another host after team sync was turned on
    /// again stays, though its home had deleted it while team sync was off.
    #[tokio::test]
    async fn a_routine_changed_elsewhere_since_stays_though_its_home_deleted_it_before() {
        let (h, mira, _chat, _chats) = running_on_book().await;
        let edit = |u: TeamUpdate| h.book.update_teammate(u, Path::new("/opt/moonlet")).unwrap();
        let standup = edit(TeamUpdate { id: mira.id.clone(), routine: Some(routine("Stand-up", "9:00")), ..Default::default() }).routines.remove(0);
        h.sync();
        switch(&h, false);
        h.sync();
        edit(TeamUpdate { id: mira.id.clone(), delete_routine: Some(standup.id.clone()), ..Default::default() });
        switch(&h, true);
        let later = moonlet_proto::types::Routine { id: standup.id, ..routine("Stand-up", "10:00") };
        h.mini.update_teammate(TeamUpdate { id: mira.id.clone(), routine: Some(later), ..Default::default() }, Path::new("/opt/moonlet")).unwrap();
        h.sync();
        for m in h.all() {
            assert_eq!(m.list_team()[0].routines.iter().map(|r| r.when.clone()).collect::<Vec<_>>(), [moonlet_proto::types::RoutineWhen::Schedule { at: "10:00".into() }]);
        }
    }

    /// X127: what the central host changed since it turned team sync on
    /// again stays, though the home hears of both at once, and what the home
    /// changed meanwhile of other fields counts too.
    #[tokio::test]
    async fn a_home_that_comes_back_takes_what_changed_since_team_sync_was_on_again() {
        let (h, mira, _chat, _chats) = running_on_book().await;
        switch(&h, false);
        h.sync();
        h.book.update_teammate(TeamUpdate { id: mira.id.clone(), role: Some("QA lead".into()), instructions: Some("Mine.".into()), ..Default::default() }, Path::new("/opt/moonlet")).unwrap();
        switch(&h, true);
        let retro = RoutinesEdit::One { set: Some(routine("Retro", "16:00")), delete: None };
        h.mini.update_on_log(&mira.id, &fields(serde_json::json!({ "connectors": [], "instructions": "Review every PR." })), Some(true), Some(retro)).unwrap();
        h.sync();
        for m in h.all() {
            let t = m.list_team().remove(0);
            assert_eq!((t.connectors, t.paused, t.instructions.as_str(), t.role.as_str()), (vec![], true, "Review every PR.", "QA lead"));
            assert_eq!(t.routines.into_iter().map(|r| r.name).collect::<Vec<_>>(), ["Retro"]);
        }
    }

    /// What member `m` gets of what central host `from` holds, up to and with
    /// the change `last` names, as the first page of a catch-up.
    fn first_page(from: &SessionManager, m: &SessionManager, last: impl Fn(&Change) -> bool) {
        let all = from.account_changes_for(&m.account_version());
        let end = all.iter().rposition(last).unwrap() + 1;
        m.apply_account(all[..end].to_vec());
    }

    /// Whether `c` turns team sync on.
    fn turns_on(c: &Change) -> bool {
        c.kind == "team_sync" && matches!(&c.op, moonlet_proto::types::ChangeOp::Set { value, .. } if *value == serde_json::json!(true))
    }

    /// X127: what the central host set after it turned team sync on again
    /// stays, though the home hears of the switch a page before it: with the
    /// connection lost between the two pages, and over a restart there too.
    #[tokio::test]
    async fn what_was_set_after_team_sync_was_on_again_stays_though_it_comes_a_page_later() {
        let bin = Path::new("/opt/moonlet");
        for restarts in [false, true] {
            let (mut h, mira, _chat, _chats) = running_on_book().await;
            switch(&h, false);
            h.sync();
            h.book.update_teammate(TeamUpdate { id: mira.id.clone(), connectors: Some(vec!["linear".into(), "github".into()]), chat_mode: Some("auto".into()), instructions: Some("Mine.".into()), ..Default::default() }, bin).unwrap();
            switch(&h, true);
            h.mini.update_on_log(&mira.id, &fields(serde_json::json!({ "connectors": [], "chat_mode": "manual", "instructions": "Review every PR." })), None, None).unwrap();
            first_page(&h.mini, &h.book, turns_on);
            assert!(h.book.team.is_synced(&ws(&h.book)));
            if restarts {
                h.book = again(&h, 1, "book");
            }
            h.sync();
            for m in h.all() {
                let t = m.list_team().remove(0);
                assert_eq!((t.connectors, t.chat_mode.as_deref(), t.instructions.as_str()), (vec![], Some("manual"), "Review every PR."), "restarts: {restarts}");
            }
        }
    }

    /// X127: what a home brings as team sync comes on again is dated as made
    /// before the switch: the central host's next change stays even at the
    /// very next count of the switch's time, whichever of the two is called
    /// first.
    #[tokio::test]
    async fn what_a_home_brings_never_ties_with_what_was_set_after_the_switch() {
        let bin = Path::new("/opt/moonlet");
        for name in ["book", "studio"] {
            let (_a, mini, _) = host("mini").await;
            let (_b, home, _) = host(name).await;
            let sync = || {
                for _ in 0..2 {
                    home.exchange_with(&mini, None);
                }
            };
            home.set_central_account(Some("mini".into()));
            mini.set_central_here(true);
            mini.referee_permissions(None);
            sync();
            let mira = hire(&home, "Mira");
            mini.set_team_sync(&ws(&mini), true).unwrap();
            sync();
            mini.set_team_sync(&ws(&mini), false).unwrap();
            sync();
            home.update_teammate(TeamUpdate { id: mira.id.clone(), chat_mode: Some("auto".into()), ..Default::default() }, bin).unwrap();
            mini.set_team_sync(&ws(&mini), true).unwrap();
            let on = mini.account_changes_for(&Default::default()).into_iter().rfind(turns_on).unwrap();
            let next = moonlet_proto::types::Stamp { n: on.stamp.n + 1, ..on.stamp };
            let set = moonlet_proto::types::ChangeOp::Set { field: "chat_mode".into(), value: serde_json::json!("acceptEdits") };
            mini.apply_account(vec![Change { stamp: next, seq: mini.own_log().unwrap().1 + 1, kind: "teammate_access".into(), id: mira.id.clone(), op: set }]);
            first_page(&mini, &home, turns_on);
            sync();
            for m in [&mini, &home] {
                assert_eq!(m.list_team()[0].chat_mode.as_deref(), Some("acceptEdits"), "{name}");
            }
        }
    }

    /// X127: a home that already has what was set after team sync was on
    /// again still brings what it narrowed and its pause; the central host's
    /// next change, not heard of yet, stays all the same.
    #[tokio::test]
    async fn a_home_brings_what_it_narrowed_and_its_pause_over_what_was_set_since() {
        let bin = Path::new("/opt/moonlet");
        let access = |v: serde_json::Value| fields(v);
        let (h, mira, _chat, _chats) = running_on_book().await;
        switch(&h, false);
        h.sync();
        h.book.update_teammate(TeamUpdate { id: mira.id.clone(), connectors: Some(vec![]), max_sessions: Some(2), instructions: Some("Mine.".into()), paused: Some(true), ..Default::default() }, bin).unwrap();
        switch(&h, true);
        h.mini.update_on_log(&mira.id, &access(serde_json::json!({ "connectors": ["linear", "github"], "max_sessions": 8, "instructions": "Review every PR." })), Some(true), None).unwrap();
        h.mini.update_on_log(&mira.id, &Default::default(), Some(false), None).unwrap();
        let heard = h.mini.own_log().unwrap().1;
        h.mini.update_on_log(&mira.id, &access(serde_json::json!({ "max_sessions": 1 })), None, None).unwrap();
        first_page(&h.mini, &h.book, |c| c.stamp.member == h.mini.own_log().unwrap().0 && c.seq == heard);
        h.sync();
        for m in h.all() {
            let t = m.list_team().remove(0);
            assert_eq!((t.connectors, t.paused, t.max_sessions, t.instructions.as_str()), (vec![], true, Some(1), "Review every PR."));
        }
    }

    /// X127: a resume made on a home with team sync off counts for the pause
    /// it ended, and never for one made after team sync was on again, though
    /// the home hears of that one later.
    #[tokio::test]
    async fn a_resume_a_home_brings_ends_no_pause_made_since() {
        let bin = Path::new("/opt/moonlet");
        for again in [false, true] {
            let (h, mira, _chat, _chats) = running_on_book().await;
            let paused = |on: bool| TeamUpdate { id: mira.id.clone(), paused: Some(on), ..Default::default() };
            h.book.update_teammate(paused(true), bin).unwrap();
            h.sync();
            switch(&h, false);
            h.sync();
            h.book.update_teammate(paused(false), bin).unwrap();
            switch(&h, true);
            if again {
                h.mini.update_on_log(&mira.id, &fields(serde_json::json!({ "role": "QA lead" })), Some(false), None).unwrap();
                h.mini.update_on_log(&mira.id, &Default::default(), Some(true), None).unwrap();
            }
            first_page(&h.mini, &h.book, turns_on);
            h.sync();
            assert_eq!(h.all().map(|m| m.list_team()[0].paused), [again; 3], "paused again: {again}");
        }
    }

    /// X127: a home offers what was changed on it, never a value it only
    /// kept: one it missed the change of, before team sync was turned on
    /// last, is taken.
    #[tokio::test]
    async fn a_value_a_home_only_kept_is_not_offered_as_team_sync_turns_on_again() {
        let (h, mira, _chat, _chats) = running_on_book().await;
        switch(&h, false);
        h.sync();
        h.book.update_teammate(TeamUpdate { id: mira.id.clone(), role: Some("QA lead".into()), ..Default::default() }, Path::new("/opt/moonlet")).unwrap();
        switch(&h, true);
        let retro = RoutinesEdit::One { set: Some(routine("Retro", "16:00")), delete: None };
        h.mini.update_on_log(&mira.id, &fields(serde_json::json!({ "connectors": [] })), Some(true), Some(retro)).unwrap();
        switch(&h, false);
        switch(&h, true);
        h.sync();
        for m in h.all() {
            let t = m.list_team().remove(0);
            assert_eq!((t.connectors, t.paused, t.role.as_str(), t.routines.len()), (vec![], true, "QA lead", 1));
        }
    }

    /// The account gets a new central host, studio, that was not in it
    /// before and has no word on team sync: book and air link to it as the
    /// daemon does, keeping the old one as referee until they have its log.
    async fn new_central(h: &Hosts) -> (tempfile::TempDir, Arc<SessionManager>) {
        let (home, studio, _) = host("studio").await;
        studio.set_central_here(true);
        studio.referee_permissions(None);
        studio.name_member("Studio");
        for m in [&h.book, &h.air] {
            m.set_central_here(false);
            if m.central_account().as_deref() == Some("mini") {
                m.set_central_account(None);
            }
            m.exchange_with(&studio, Some("studio"));
        }
        sync_with(&studio, h);
        (home, studio)
    }

    /// Links book and air to `central`, each with what the others wrote.
    fn sync_with(central: &SessionManager, h: &Hosts) {
        for _ in 0..3 {
            for m in [&h.book, &h.air] {
                m.exchange_with(central, None);
                m.sync_team();
            }
        }
    }

    /// X127: what the central host before took away stays away under a new
    /// one, while the teammate waits and on the home the user gives it.
    #[tokio::test]
    #[ignore = "team sync is not ready yet"]
    async fn access_a_central_host_before_took_away_stays_away_under_a_new_one() {
        let (h, mira, _chat, _chats) = running_on_book().await;
        h.mini.update_on_log(&mira.id, &fields(serde_json::json!({ "connectors": [] })), None, None).unwrap();
        h.sync();
        let (_home, studio) = new_central(&h).await;
        studio.set_team_sync(&ws(&h.book), true).unwrap();
        sync_with(&studio, &h);
        for m in [&studio, &h.book, &h.air] {
            assert_eq!(m.list_team()[0].connectors, Vec::<String>::new());
        }
        studio.move_teammate_home(&mira.id, "book", 0).unwrap();
        sync_with(&studio, &h);
        for m in [&studio, &h.book, &h.air] {
            let t = m.list_team().remove(0);
            assert_eq!((t.home.as_deref(), t.home_epoch, t.connectors), (Some("book"), 2, vec![]));
        }
    }

    /// X127: a teammate that waits for its home is the log's on every host, so
    /// with no word on team sync an edit is refused with what it waits for,
    /// and with team sync on it goes to every host.
    #[tokio::test]
    #[ignore = "team sync is not ready yet"]
    async fn a_teammate_that_waits_is_changed_only_while_team_sync_is_on() {
        let (h, mira, _chat, _chats) = running_on_book().await;
        let bin = Path::new("/opt/moonlet");
        let (_home, studio) = new_central(&h).await;
        let edit = || TeamUpdate { id: mira.id.clone(), instructions: Some("Review every PR.".into()), ..Default::default() };
        for m in [&studio, &h.book, &h.air] {
            assert_eq!(m.update_teammate(edit(), bin).unwrap_err().to_string(), "Mira waits: choose where it runs. Last on MacBook.");
            assert_eq!(m.list_team()[0].instructions, "");
        }
        studio.set_team_sync(&ws(&h.book), true).unwrap();
        sync_with(&studio, &h);
        h.air.update_teammate(edit(), bin).unwrap();
        sync_with(&studio, &h);
        for m in [&studio, &h.book, &h.air] {
            let t = m.list_team().remove(0);
            assert_eq!((listed(m, &mira.id), t.instructions.as_str()), (waits(false), "Review every PR."));
        }
    }

    /// X127: the home chosen under a new central host for a teammate another
    /// one gave a home takes the narrower of what that host set before,
    /// which counts again, and what was set last.
    #[tokio::test]
    #[ignore = "team sync is not ready yet"]
    async fn a_home_chosen_under_a_new_central_host_takes_the_narrower_access() {
        let (h, mira, _chat, _chats) = running_on_book().await;
        let bin = Path::new("/opt/moonlet");
        let wide = TeamUpdate { chat_mode: Some("auto".into()), mode: Some("acceptEdits".into()), connectors: Some(vec!["linear".into(), "notion".into()]), edits_team: Some(true), board_changes: Some(false), max_sessions: Some(0), spend_per_day: Some(5.0), ..Default::default() };
        h.book.update_teammate(TeamUpdate { id: mira.id.clone(), ..wide }, bin).unwrap();
        h.sync();
        h.mini.move_home(&mira.id, "air", 1).unwrap();
        let last = serde_json::json!({ "chat_mode": "manual", "mode": "auto", "connectors": ["notion", "slack"], "edits_team": false, "board_changes": true, "max_sessions": 2, "spend_per_day": 0 });
        h.mini.update_on_log(&mira.id, &fields(last), None, None).unwrap();
        h.sync();
        let (_home, studio) = new_central(&h).await;
        studio.set_team_sync(&ws(&h.book), true).unwrap();
        sync_with(&studio, &h);
        studio.move_teammate_home(&mira.id, "book", 0).unwrap();
        sync_with(&studio, &h);
        for m in [&studio, &h.book, &h.air] {
            let t = m.list_team().remove(0);
            assert_eq!((t.home.as_deref(), t.chat_mode.as_deref(), t.mode.as_deref(), t.connectors), (Some("book"), Some("manual"), Some("acceptEdits"), vec!["notion".to_string()]));
            assert_eq!((t.edits_team, t.board_changes, t.max_sessions, t.spend_per_day), (false, false, Some(2), Some(5.0)));
        }
    }

    /// X127: access taken away while a teammate's home was offline stays away
    /// though that host hears of it only under a new central host: it does
    /// not offer what it kept over a later change, whoever's.
    #[tokio::test]
    #[ignore = "team sync is not ready yet"]
    async fn access_a_home_missed_the_change_of_is_not_offered_under_a_new_central_host() {
        let (h, mira, _chat, _chats) = running_on_book().await;
        h.mini.move_home(&mira.id, "air", 1).unwrap();
        h.sync();
        h.mini.update_on_log(&mira.id, &fields(serde_json::json!({ "connectors": [] })), None, None).unwrap();
        h.book.apply_account(h.mini.account_changes_for(&h.book.account_version()));
        h.air.set_central_account(Some("studio".into()));
        let (_home, studio) = new_central(&h).await;
        studio.set_team_sync(&ws(&h.book), true).unwrap();
        sync_with(&studio, &h);
        studio.move_teammate_home(&mira.id, "air", 0).unwrap();
        sync_with(&studio, &h);
        let t = h.air.list_team().remove(0);
        assert_eq!((t.home.as_deref(), t.connectors), (Some("air"), vec![]));
    }

    /// X127: an edit made on a home while team sync was off counts also when
    /// the home moved before that host heard of team sync again; its access
    /// does not, then or as that host is chosen again later.
    #[tokio::test]
    async fn an_edit_made_while_team_sync_was_off_counts_though_the_home_moved_since() {
        let h = hosts().await;
        switch(&h, true);
        h.sync();
        let mira = hire(&h.book, "Mira");
        h.sync();
        switch(&h, false);
        h.sync();
        h.book.update_teammate(TeamUpdate { id: mira.id.clone(), instructions: Some("Review every PR.".into()), edits_team: Some(true), ..Default::default() }, Path::new("/opt/moonlet")).unwrap();
        switch(&h, true);
        h.mini.move_home(&mira.id, "air", 1).unwrap();
        h.sync();
        for m in h.all() {
            let t = m.list_team().remove(0);
            assert_eq!((t.home.as_deref(), t.instructions.as_str(), t.edits_team), (Some("air"), "Review every PR.", false));
        }
        let (_home, studio) = new_central(&h).await;
        studio.set_team_sync(&ws(&h.book), true).unwrap();
        sync_with(&studio, &h);
        studio.move_teammate_home(&mira.id, "book", 0).unwrap();
        sync_with(&studio, &h);
        let t = h.book.list_team().remove(0);
        assert_eq!((t.home.as_deref(), t.edits_team), (Some("book"), false));
    }

    /// `central`, called `name`, is the central host of each of `members`,
    /// which hear of it as over their link: what each wrote goes there, it
    /// gets the others', and the central host names itself.
    fn joined(central: &SessionManager, name: &str, members: &[&SessionManager]) {
        for m in members.iter().filter(|m| m.central_account().as_deref() != Some(name)) {
            m.set_central_here(false);
            m.set_central_account(None);
        }
        for _ in 0..3 {
            for m in members {
                m.exchange_with(central, Some(name));
                m.sync_team();
            }
        }
        central.sync_team();
    }

    /// Member `m` becomes the central host in place of `before`.
    fn takes_over(m: &SessionManager, before: &str) {
        m.set_central_here(true);
        m.set_central_account(None);
        m.referee_permissions(Some(before));
    }

    /// What host `m` lists of teammate `id`: its home, that home's number,
    /// what it waits for, and whether it runs there.
    fn listed(m: &SessionManager, id: &str) -> Option<(Option<String>, u64, Option<HomeWait>, bool)> {
        let wait = |w| if let HomeWait::Choose { unheard, .. } = w { HomeWait::Choose { unheard, by: None, at: 0 } } else { w };
        m.list_team().into_iter().find(|t| t.id == id).map(|t| (t.home, t.home_epoch, t.home_wait.map(wait), t.runs_here))
    }

    /// What [`listed`] gives of one that waits for the user's choice of a home.
    fn waits(unheard: bool) -> Option<(Option<String>, u64, Option<HomeWait>, bool)> {
        Some((None, 0, Some(HomeWait::Choose { unheard, by: None, at: 0 }), false))
    }

    /// X127: a member that takes over as the central host counts no home from
    /// before. Every host lists each teammate that had one as waiting for the
    /// user's choice, with its last home and whether that host heard, and
    /// none runs it until the user gives it a home, once.
    #[tokio::test]
    async fn a_member_that_takes_over_asks_for_every_home_and_none_runs_until_it_is_given() {
        let (h, mira, _chat, _chats) = running_on_book().await;
        let noa = hire(&h.mini, "Noa");
        h.sync();
        takes_over(&h.air, "mini");
        assert_eq!((listed(&h.air, &mira.id), listed(&h.air, &noa.id)), (waits(true), waits(true)));
        joined(&h.air, "air", &[&h.book, &h.mini]);
        for m in h.all() {
            assert_eq!((listed(m, &mira.id), listed(m, &noa.id)), (waits(false), waits(false)));
            let last: Vec<Option<String>> = m.list_team().into_iter().map(|t| t.home_name).collect();
            assert_eq!(last, [Some("MacBook".to_string()), Some("Studio mini".to_string())]);
            assert_eq!(m.teammate_chat(&noa.id, Path::new("/opt/moonlet")).unwrap_err().to_string(), "Noa waits: choose where it runs. Last on Studio mini.");
        }
        assert_eq!((runs(&h, &mira.id), runs(&h, &noa.id)), (vec![], vec![]));

        h.air.move_teammate_home(&mira.id, "book", 0).unwrap();
        joined(&h.air, "air", &[&h.book, &h.mini]);
        assert_eq!(listed(&h.book, &mira.id), Some((Some("book".into()), 2, Some(HomeWait::Confirm), false)));
        confirm(&h.book, &mira.id, 2).unwrap();
        assert_eq!((runs(&h, &mira.id), runs(&h, &noa.id)), (vec!["book"], vec![]));
    }

    /// X127: a teammate let go on its home while team sync was off stays let go
    /// as another central host takes over, on every host.
    #[tokio::test]
    async fn a_let_go_while_team_sync_was_off_stays_final_under_a_new_central_host() {
        let (h, mira, _chat, _chats) = running_on_book().await;
        switch(&h, false);
        h.sync();
        h.book.let_go_teammate(&mira.id).unwrap();
        h.sync();
        takes_over(&h.air, "mini");
        joined(&h.air, "air", &[&h.book, &h.mini]);
        for m in h.all() {
            assert_eq!(m.list_team(), vec![]);
        }
    }

    /// X127: the central host resumes a teammate that waits for its home, and
    /// it stays so.
    #[tokio::test]
    async fn the_central_host_resumes_a_teammate_that_waits() {
        let (h, mira, _chat, _chats) = running_on_book().await;
        let paused = |on| TeamUpdate { id: mira.id.clone(), paused: Some(on), ..Default::default() };
        h.book.update_teammate(paused(true), Path::new("/opt/moonlet")).unwrap();
        h.sync();
        takes_over(&h.air, "mini");
        joined(&h.air, "air", &[&h.book, &h.mini]);
        assert_eq!(h.all().map(|m| m.list_team()[0].paused), [true; 3]);
        h.air.update_teammate(paused(false), Path::new("/opt/moonlet")).unwrap();
        joined(&h.air, "air", &[&h.book, &h.mini]);
        assert_eq!(h.all().map(|m| m.list_team()[0].paused), [false; 3]);
    }

    /// X127: a teammate that has to wait does not run on a host that cannot
    /// save its team then, and waits there once it can.
    #[tokio::test]
    async fn a_teammate_that_waits_does_not_run_on_a_host_that_cannot_save_its_team() {
        let (h, mira, _chat, _chats) = running_on_book().await;
        let blocked = not_saved(&h, 1);
        takes_over(&h.air, "mini");
        joined(&h.air, "air", &[&h.book, &h.mini]);
        assert_eq!((runs(&h, &mira.id), titles(&h.book)), (vec![], vec![]));
        drop(blocked);
        h.book.save_team_again();
        joined(&h.air, "air", &[&h.book, &h.mini]);
        assert_eq!(listed(&h.book, &mira.id), waits(false));
    }

    /// X127: access widened on its home while team sync was off is not
    /// offered while the teammate waits for a home, nor does it go with it.
    #[tokio::test]
    async fn access_widened_while_team_sync_was_off_does_not_count_as_the_teammate_waits() {
        let (h, mira, _chat, _chats) = running_on_book().await;
        switch(&h, false);
        h.sync();
        h.book.update_teammate(TeamUpdate { id: mira.id.clone(), chat_mode: Some("auto".into()), ..Default::default() }, Path::new("/opt/moonlet")).unwrap();
        takes_over(&h.air, "mini");
        joined(&h.air, "air", &[&h.book, &h.mini]);
        h.air.set_team_sync(&ws(&h.air), true).unwrap();
        joined(&h.air, "air", &[&h.book, &h.mini]);
        h.air.move_teammate_home(&mira.id, "book", 0).unwrap();
        joined(&h.air, "air", &[&h.book, &h.mini]);
        for m in h.all() {
            assert_eq!(m.list_team()[0].chat_mode.as_deref(), Some("manual"));
        }
    }

    /// X127: access narrowed on a home while team sync was off stays so as the
    /// teammate waits, and on the home it is given.
    #[tokio::test]
    async fn access_narrowed_while_team_sync_was_off_stays_so_as_the_teammate_waits() {
        let (h, mira, _chat, _chats) = running_on_book().await;
        switch(&h, false);
        h.sync();
        h.book.update_teammate(TeamUpdate { id: mira.id.clone(), connectors: Some(vec![]), ..Default::default() }, Path::new("/opt/moonlet")).unwrap();
        takes_over(&h.air, "mini");
        joined(&h.air, "air", &[&h.book, &h.mini]);
        h.air.set_team_sync(&ws(&h.air), true).unwrap();
        joined(&h.air, "air", &[&h.book, &h.mini]);
        h.air.move_teammate_home(&mira.id, "book", 0).unwrap();
        joined(&h.air, "air", &[&h.book, &h.mini]);
        for m in h.all() {
            assert_eq!(m.list_team()[0].connectors, Vec::<String>::new());
        }
    }

    /// X127: a teammate that waits is as the account has it on every host,
    /// also on the one that kept it as its own with team sync off: what was
    /// edited while that host was away counts there too.
    #[tokio::test]
    async fn a_teammate_that_waits_is_as_the_account_has_it_on_the_host_that_kept_it() {
        let (h, mira, _chat, _chats) = running_on_book().await;
        switch(&h, false);
        h.sync();
        takes_over(&h.air, "mini");
        joined(&h.air, "air", &[&h.mini]);
        h.air.set_team_sync(&ws(&h.air), true).unwrap();
        h.air.update_teammate(TeamUpdate { id: mira.id.clone(), instructions: Some("Review every PR.".into()), role: Some("QA lead".into()), ..Default::default() }, Path::new("/opt/moonlet")).unwrap();
        h.air.set_team_sync(&ws(&h.air), false).unwrap();
        joined(&h.air, "air", &[&h.book, &h.mini]);
        for m in h.all() {
            let t = m.list_team().remove(0);
            assert_eq!((t.instructions.as_str(), t.role.as_str(), t.runs_here), ("Review every PR.", "QA lead", false));
        }
    }

    /// X127: a limit lowered on a home while team sync was off counts on the
    /// home given next, though the lower one was that host's own word before
    /// and only the higher one, set last on the account, is what others see.
    #[tokio::test]
    async fn a_limit_lowered_while_team_sync_was_off_counts_on_the_home_given_next() {
        let bin = Path::new("/opt/moonlet");
        let (h, mira, _chat, _chats) = running_on_book().await;
        let limit = |n: u32| TeamUpdate { id: mira.id.clone(), max_sessions: Some(n), ..Default::default() };
        h.book.update_teammate(limit(2), bin).unwrap();
        h.sync();
        h.mini.update_teammate(limit(8), bin).unwrap();
        h.sync();
        assert_eq!(h.book.list_team()[0].max_sessions, Some(8));
        switch(&h, false);
        h.sync();
        h.book.update_teammate(limit(2), bin).unwrap();
        takes_over(&h.air, "mini");
        joined(&h.air, "air", &[&h.book, &h.mini]);
        h.air.set_team_sync(&ws(&h.air), true).unwrap();
        joined(&h.air, "air", &[&h.book, &h.mini]);
        h.air.move_teammate_home(&mira.id, "air", 0).unwrap();
        joined(&h.air, "air", &[&h.book, &h.mini]);
        assert_eq!(h.all().map(|m| m.list_team()[0].max_sessions), [Some(2); 3]);
    }

    /// X127: a chat mode the central host widened counts no more on the home
    /// that took it once another host is the central host, also while the home
    /// has a change of its own to send.
    #[tokio::test]
    async fn access_an_earlier_central_host_widened_does_not_count_as_the_teammate_waits() {
        let (h, mira, _chat, _chats) = running_on_book().await;
        h.mini.update_teammate(TeamUpdate { id: mira.id.clone(), chat_mode: Some("auto".into()), ..Default::default() }, Path::new("/opt/moonlet")).unwrap();
        h.sync();
        assert_eq!(h.book.list_team()[0].chat_mode.as_deref(), Some("auto"));
        switch(&h, false);
        h.sync();
        h.book.update_teammate(TeamUpdate { id: mira.id.clone(), instructions: Some("Mine.".into()), ..Default::default() }, Path::new("/opt/moonlet")).unwrap();
        takes_over(&h.air, "mini");
        joined(&h.air, "air", &[&h.book, &h.mini]);
        assert_eq!(h.book.list_team()[0].chat_mode.as_deref(), Some("manual"));
    }

    /// X127: a wider chat mode set on its home while team sync was off is
    /// offered as team sync is on again. Where the central host wrote another
    /// one meanwhile, as it gave the home, only a narrower one is, also when
    /// this host could not save that it heard.
    #[tokio::test]
    async fn access_changed_on_the_account_since_it_was_kept_is_offered_only_where_narrower() {
        let bin = Path::new("/opt/moonlet");
        for (given, counts) in [(false, "auto"), (true, "manual")] {
            let (h, mira, _chat, _chats) = running_on_book().await;
            switch(&h, false);
            h.sync();
            h.book.update_teammate(TeamUpdate { id: mira.id.clone(), chat_mode: Some("auto".into()), ..Default::default() }, bin).unwrap();
            if given {
                takes_over(&h.air, "mini");
                joined(&h.air, "air", &[&h.book, &h.mini]);
                let blocked = not_saved(&h, 1);
                h.air.move_teammate_home(&mira.id, "book", 0).unwrap();
                joined(&h.air, "air", &[&h.book, &h.mini]);
                h.air.set_team_sync(&ws(&h.air), true).unwrap();
                joined(&h.air, "air", &[&h.book, &h.mini]);
                drop(blocked);
                h.book.save_team_again();
                joined(&h.air, "air", &[&h.book, &h.mini]);
            } else {
                switch(&h, true);
                h.sync();
            }
            for m in h.all() {
                assert_eq!(m.list_team()[0].chat_mode.as_deref(), Some(counts), "given: {given}");
            }
        }
    }

    /// X127: a chat mode never set at the hire, set on the last home with
    /// team sync off and otherwise on another host, is the stricter of the two
    /// as the teammate waits, and each host starts and lists it.
    #[tokio::test]
    async fn a_chat_mode_first_set_on_two_hosts_is_the_stricter_as_the_teammate_waits() {
        let bin = Path::new("/opt/moonlet");
        let (h, mira, _chat, _chats) = running_on_book().await;
        let chat_mode = |m: &str| TeamUpdate { id: mira.id.clone(), chat_mode: Some(m.into()), ..Default::default() };
        assert_eq!(h.book.list_team()[0].chat_mode, None);
        switch(&h, false);
        h.sync();
        h.book.update_teammate(chat_mode("auto"), bin).unwrap();
        takes_over(&h.air, "mini");
        joined(&h.air, "air", &[&h.mini]);
        h.air.set_team_sync(&ws(&h.air), true).unwrap();
        h.air.update_teammate(chat_mode("acceptEdits"), bin).unwrap();
        joined(&h.air, "air", &[&h.book, &h.mini]);
        let again = reopen(h._homes[1].path(), "book");
        again.sync_team();
        for m in h.all().into_iter().chain([&again]) {
            let t = m.list_team().remove(0);
            assert_eq!((t.chat_mode.as_deref(), t.runs_here), (Some("acceptEdits"), false));
        }
    }

    /// X127: a mode on the account that this version does not know is as
    /// never set: the home that has its own takes the one of a hire.
    #[tokio::test]
    async fn a_mode_this_version_does_not_know_is_as_never_set_on_the_home_that_has_its_own() {
        let (h, mira, _chat, _chats) = running_on_book().await;
        switch(&h, false);
        h.sync();
        h.book.update_teammate(TeamUpdate { id: mira.id.clone(), mode: Some("auto".into()), ..Default::default() }, Path::new("/opt/moonlet")).unwrap();
        written_by_itself(&h.mini, "teammate_access", &mira.id, "mode", serde_json::json!("warp"));
        h.sync();
        let t = h.book.list_team().remove(0);
        assert_eq!((t.mode.as_deref(), t.runs_here), (Some("manual"), true));
    }

    /// X127: a resume dated later than it was written is as never set: a
    /// teammate paused after it is paused on every host, whatever time it says.
    #[tokio::test]
    async fn a_resume_dated_later_than_it_was_written_keeps_no_pause_from_counting() {
        for says in [u64::MAX, now_ms() + 48 * 3_600_000] {
            let (h, mira, _chat, _chats) = running_on_book().await;
            let bin = Path::new("/opt/moonlet");
            let paused = |paused: bool| TeamUpdate { id: mira.id.clone(), paused: Some(paused), ..Default::default() };
            written_by_itself(&h.book, "teammate_access", &mira.id, "resumed_at", serde_json::json!(says));
            h.sync();
            h.air.update_teammate(paused(true), bin).unwrap();
            h.sync();
            assert_eq!(h.all().map(|m| m.list_team()[0].paused), [true; 3], "{says}");
            h.book.update_teammate(paused(false), bin).unwrap();
            h.sync();
            assert_eq!(h.all().map(|m| m.list_team()[0].paused), [false; 3], "{says}");
            // Paused with team sync off, it goes on the account as it is on again.
            switch(&h, false);
            h.sync();
            written_by_itself(&h.book, "teammate_access", &mira.id, "resumed_at", serde_json::json!(says));
            h.book.update_teammate(paused(true), bin).unwrap();
            switch(&h, true);
            h.sync();
            assert_eq!(h.all().map(|m| m.list_team()[0].paused), [true; 3], "{says}, team sync on again");
        }
    }

    /// X127: what a central host changed after a switch off no other host
    /// heard of goes to the others once it is a member, as nobody changed it
    /// since.
    #[tokio::test]
    async fn a_text_changed_after_a_switch_nobody_heard_of_goes_to_the_others() {
        let (h, _mira, _chat, _chats) = running_on_book().await;
        let noa = hire(&h.mini, "Noa");
        let text = |text: &str| TeamUpdate { id: noa.id.clone(), instructions: Some(text.into()), ..Default::default() };
        h.mini.update_teammate(text("Test it."), Path::new("/opt/moonlet")).unwrap();
        h.sync();
        switch(&h, false);
        h.mini.update_teammate(text("Test it twice."), Path::new("/opt/moonlet")).unwrap();
        takes_over(&h.air, "mini");
        joined(&h.air, "air", &[&h.book, &h.mini]);
        h.air.set_team_sync(&ws(&h.air), true).unwrap();
        joined(&h.air, "air", &[&h.book, &h.mini]);
        for m in h.all() {
            assert_eq!(m.list_team().into_iter().find(|t| t.id == noa.id).unwrap().instructions, "Test it twice.");
        }
    }

    /// X127: a home the central host gave before another took the role counts
    /// no more as it takes the role again: the user is asked, whatever homes
    /// came between.
    #[tokio::test]
    async fn a_home_a_central_host_gave_in_an_earlier_time_counts_no_more_as_it_takes_over_again() {
        let (h, mira, _chat, _chats) = running_on_book().await;
        takes_over(&h.air, "mini");
        joined(&h.air, "air", &[&h.book, &h.mini]);
        h.air.move_teammate_home(&mira.id, "air", 0).unwrap();
        joined(&h.air, "air", &[&h.book, &h.mini]);
        confirm(&h.air, &mira.id, 2).unwrap();
        assert_eq!(runs(&h, &mira.id), ["air"]);

        takes_over(&h.mini, "air");
        joined(&h.mini, "mini", &[&h.book, &h.air]);
        for m in h.all() {
            assert_eq!((listed(m, &mira.id), m.list_team()[0].home_name.as_deref()), (waits(false), Some("Air")));
        }
        assert_eq!(runs(&h, &mira.id), Vec::<&str>::new());
        h.mini.move_teammate_home(&mira.id, "book", 0).unwrap();
        joined(&h.mini, "mini", &[&h.book, &h.air]);
        assert_eq!(listed(&h.book, &mira.id), Some((Some("book".into()), 3, Some(HomeWait::Confirm), false)));
    }

    /// X127: every host lists a teammate that waits for its home, whatever
    /// the new central host says of team sync, and the user gives it one all
    /// the same.
    #[tokio::test]
    #[ignore = "team sync is not ready yet"]
    async fn every_host_lists_a_teammate_that_waits_for_its_home_whatever_team_sync_is() {
        for said in [None, Some(false), Some(true)] {
            let (h, mira, _chat, _chats) = running_on_book().await;
            let (_home, studio) = new_central(&h).await;
            if let Some(on) = said {
                studio.set_team_sync(&ws(&h.book), true).unwrap();
                studio.set_team_sync(&ws(&h.book), on).unwrap();
            }
            sync_with(&studio, &h);
            for m in [&studio, &h.book, &h.air] {
                let t = m.list_team().remove(0);
                assert_eq!((listed(m, &mira.id), t.home_name.as_deref()), (waits(false), Some("MacBook")), "{said:?}");
            }
            studio.move_teammate_home(&mira.id, "air", 0).unwrap();
            sync_with(&studio, &h);
            assert_eq!(listed(&h.air, &mira.id), Some((Some("air".into()), 2, Some(HomeWait::Confirm), false)), "{said:?}");
            let t = confirm(&h.air, &mira.id, 2).unwrap();
            assert_eq!((t.name.as_str(), t.connectors, runs(&h, &mira.id)), ("Mira", vec![], vec!["air"]), "a host that never set its access has it as at a hire: {said:?}");
            assert_eq!(titles(&h.book), Vec::<String>::new(), "{said:?}");
        }
    }

    /// X127: a member that deletes a teammate's home from its own log changes
    /// nothing: the home counts on, and under a new central host the user is
    /// still asked for it.
    #[tokio::test]
    #[ignore = "team sync is not ready yet"]
    async fn a_member_that_deletes_a_home_changes_nothing() {
        let (h, mira, _chat, _chats) = running_on_book().await;
        let (name, count) = h.air.own_log().unwrap();
        h.air.apply_account(vec![Change {
            stamp: moonlet_proto::types::Stamp { ms: now_ms(), n: 0, member: name },
            seq: count + 1,
            kind: "teammate_home".into(),
            id: mira.id.clone(),
            op: moonlet_proto::types::ChangeOp::Delete,
        }]);
        h.sync();
        assert_eq!(runs(&h, &mira.id), ["book"]);
        let (_home, studio) = new_central(&h).await;
        studio.set_team_sync(&ws(&h.book), true).unwrap();
        sync_with(&studio, &h);
        for m in [&studio, &h.book, &h.air] {
            assert_eq!(listed(m, &mira.id), waits(false));
        }
    }

    /// X127: a teammate no central host ever gave a home runs on through a
    /// change of central host, its chat too, and gets its first home by
    /// itself once team sync is on.
    #[tokio::test]
    async fn nobody_is_asked_for_a_teammate_no_central_host_gave_a_home() {
        let h = hosts().await;
        let bin = Path::new("/opt/moonlet");
        let mira = hire(&h.book, "Mira");
        let chat = h.book.teammate_chat(&mira.id, bin).unwrap();
        takes_over(&h.air, "mini");
        joined(&h.air, "air", &[&h.book, &h.mini]);
        assert_eq!((listed(&h.book, &mira.id), runs(&h, &mira.id)), (Some((None, 0, None, true)), vec!["book"]));
        assert_eq!(h.book.teammate_chat(&mira.id, bin).unwrap(), chat);
        h.air.set_team_sync(&ws(&h.air), true).unwrap();
        joined(&h.air, "air", &[&h.book, &h.mini]);
        for m in h.all() {
            assert_eq!(listed(m, &mira.id).map(|(home, n, wait, _)| (home, n, wait)), Some((Some("book".into()), 1, None)));
        }
        assert_eq!(runs(&h, &mira.id), ["book"]);
    }

    /// X127: the first link of a Mac asks for no home, though it had team
    /// sync on while it was alone: its teammates run on there, whether the
    /// central host has said that team sync is on or not.
    #[tokio::test]
    async fn the_first_link_of_a_mac_that_was_alone_asks_for_no_home() {
        for on in [false, true] {
            let (_a, solo, _) = host("solo").await;
            solo.set_central_here(true);
            solo.referee_permissions(None);
            solo.set_team_sync(&ws(&solo), true).unwrap();
            let mira = hire(&solo, "Mira");
            assert_eq!(listed(&solo, &mira.id), Some((Some("solo".into()), 1, None, true)));
            let (_b, studio, _) = host("studio").await;
            studio.set_central_here(true);
            studio.referee_permissions(None);
            joined(&studio, "studio", &[&solo]);
            if on {
                studio.set_team_sync(&ws(&solo), true).unwrap();
                joined(&studio, "studio", &[&solo]);
            }
            let t = solo.list_team().remove(0);
            assert_eq!((t.home_wait, t.runs_here), (None, true), "team sync on: {on}");
            assert_eq!(studio.list_team().first().map(|t| (t.home.clone(), t.home_epoch, t.home_wait.clone())), on.then(|| (Some("solo".to_string()), 1, None)));
        }
    }

    /// X127: who the central host is, a host takes from its own link alone. A
    /// member that writes that it is the central host, and homes with it,
    /// gives none on another host, and no teammate waits for it.
    #[tokio::test]
    async fn a_member_that_names_itself_the_central_host_gives_no_home_and_makes_no_teammate_wait() {
        let (h, mira, chat, _chats) = running_on_book().await;
        written_by_itself(&h.air, "referee", "air", "since", serde_json::json!(now_ms()));
        written_by_itself(&h.air, "referee", "mini", "since", serde_json::json!(now_ms()));
        written_by_itself(&h.air, "teammate_home", &mira.id, "host", serde_json::json!("air"));
        written_by_itself(&h.air, "teammate_home", &mira.id, "epoch", serde_json::json!(5));
        h.sync();
        for m in h.all() {
            assert_eq!(listed(m, &mira.id).map(|(home, n, wait, _)| (home, n, wait)), Some((Some("book".into()), 1, None)));
        }
        assert_eq!((runs(&h, &mira.id), h.book.teammate_chat(&mira.id, Path::new("/opt/moonlet")).unwrap()), (vec!["book"], chat));
    }

    /// Every record in `m`'s log of who the central host is.
    fn terms(m: &SessionManager) -> usize {
        m.account_changes_for(&Default::default()).iter().filter(|c| c.kind == "referee").count()
    }

    /// The user gives `id` a home on air under central host `new`, takes its
    /// connector away there and confirms it on air. mini hears nothing.
    fn given_to_air_under(h: &Hosts, new: &SessionManager, name: &str, id: &str) {
        let others: Vec<&SessionManager> = [&*h.book, &*h.air].into_iter().filter(|m| !std::ptr::eq(*m, new)).collect();
        joined(new, name, &others);
        new.set_team_sync(&ws(&h.book), true).unwrap();
        joined(new, name, &others);
        new.move_teammate_home(id, "air", 0).unwrap();
        joined(new, name, &others);
        confirm(&h.air, id, listed(&h.air, id).unwrap().1).unwrap();
        h.air.update_teammate(TeamUpdate { id: id.into(), connectors: Some(vec![]), ..Default::default() }, Path::new("/opt/moonlet")).unwrap();
        joined(new, name, &others);
        assert_eq!(runs_on(&[&h.book, &h.air], id), 1);
    }

    /// On how many of `hosts` teammate `id` runs.
    fn runs_on(hosts: &[&SessionManager], id: &str) -> usize {
        hosts.iter().filter(|m| m.list_team().iter().any(|t| t.id == id && m.runs_here(t).is_ok())).count()
    }

    /// X127: the Macs go back to a central host that never heard that another
    /// took its place, a member of its account or a host new to it: no home it
    /// gave before counts, on any host, also before it has heard, and access
    /// taken away meanwhile stays away. The user gives the home once, and it
    /// stays given.
    #[tokio::test]
    #[ignore = "team sync is not ready yet"]
    async fn a_central_host_that_never_heard_it_was_replaced_asks_for_every_home_as_the_macs_come_back() {
        for name in ["air", "studio"] {
            let (h, mira, _chat, _chats) = running_on_book().await;
            let (_home, studio, _) = host("studio").await;
            studio.set_central_here(true);
            studio.referee_permissions(None);
            studio.name_member("Studio");
            if name == "air" {
                takes_over(&h.air, "mini");
            }
            given_to_air_under(&h, if name == "air" { &h.air } else { &studio }, name, &mira.id);

            // On book, linked again, before mini has read a thing.
            h.book.set_central_account(None);
            h.book.set_central_account(Some("mini".into()));
            assert_eq!((listed(&h.book, &mira.id), h.book.list_team()[0].connectors.len()), (waits(true), 0), "{name}, before mini heard");

            joined(&h.mini, "mini", &[&h.book, &h.air]);
            let took = h.all().map(|m| match m.list_team().remove(0).home_wait {
                Some(HomeWait::Choose { by, at, .. }) => (by, now_ms().abs_diff(at) < 60_000),
                wait => panic!("{wait:?}"),
            });
            assert_eq!(took, [(); 3].map(|_| (Some(if name == "air" { "Air" } else { "Studio" }.to_string()), true)), "{name}");
            for m in h.all() {
                assert_eq!((listed(m, &mira.id).map(|(home, _, wait, runs)| (home, matches!(wait, Some(HomeWait::Choose { .. })), runs)), m.list_team()[0].connectors.len()), (Some((None, true, false)), 0), "{name}");
            }
            h.mini.move_teammate_home(&mira.id, "book", 0).unwrap();
            h.sync();
            confirm(&h.book, &mira.id, listed(&h.book, &mira.id).unwrap().1).unwrap();
            h.sync();
            assert_eq!((runs(&h, &mira.id), h.book.list_team()[0].connectors.len()), (vec!["book"], 0), "{name}, given again");
        }
    }

    /// X127: the same as a Mac starts again before it hears from anyone: what
    /// its log says is enough for its teammates to wait.
    #[tokio::test]
    async fn a_host_that_starts_again_knows_that_its_central_host_was_replaced() {
        let (h, mira, _chat, _chats) = running_on_book().await;
        takes_over(&h.air, "mini");
        given_to_air_under(&h, &h.air, "air", &mira.id);
        h.book.set_central_account(None);
        h.book.set_central_account(Some("mini".into()));
        h.mini.apply_account(h.book.own_changes_for(&h.mini));
        for (n, name) in [(0, "mini"), (1, "book")] {
            let again = reopen(h._homes[n].path(), name);
            again.set_central_here(n == 0);
            again.sync_team();
            let t = again.list_team().remove(0);
            assert!((matches!(t.home_wait, Some(HomeWait::Choose { .. })), t.runs_here) == (true, false), "{name}: {t:?}");
        }
    }

    /// X127: a Mac that stopped after its link named another central host and
    /// before it wrote that down writes it as that host names itself, or, as
    /// the central host itself, at its next start.
    #[tokio::test]
    async fn a_change_of_central_host_cut_short_by_a_stop_is_written_at_the_next_start() {
        let (h, mira, _chat, _chats) = running_on_book().await;
        let (_home, studio, _) = host("studio").await;
        studio.set_central_here(true);
        studio.referee_permissions(None);
        // book's link names studio, its account.json still mini.
        let book = reopen(h._homes[1].path(), "book");
        book.set_central_here(false);
        book.exchange_with(&studio, Some("studio"));
        book.set_central_account(None);
        book.set_central_account(Some("mini".into()));
        assert_eq!(listed(&book, &mira.id), waits(true));

        // book links to studio while its account cannot be saved: the next
        // word of studio writes it.
        let (h, mira, _chat, _chats) = running_on_book().await;
        let (file, aside) = (h._homes[1].path().join("account.json"), h._homes[1].path().join("aside"));
        std::fs::rename(&file, &aside).unwrap();
        std::fs::create_dir(&file).unwrap();
        h.book.set_central_account(None);
        h.book.set_central_account(Some("studio".into()));
        std::fs::remove_dir(&file).unwrap();
        std::fs::rename(&aside, &file).unwrap();
        h.book.set_central_account(Some("studio".into()));
        h.book.set_central_account(None);
        h.book.set_central_account(Some("mini".into()));
        assert_eq!(listed(&h.book, &mira.id), waits(true));

        // air's link names no central host any more: stopped before, and
        // after, its account.json let go of mini.
        for let_go in [false, true] {
            let (h, mira, _chat, _chats) = running_on_book().await;
            // It was a central host of its own once.
            written_by_itself(&h.air, "referee", "air", "since", serde_json::json!(1));
            h.air.set_central_here(true);
            if let_go {
                h.air.set_central_account(None);
            }
            let air = reopen(h._homes[2].path(), "air");
            air.set_central_here(true);
            air.referee_permissions(None);
            assert_eq!((listed(&air, &mira.id), air.central_account()), (waits(true), None), "let go: {let_go}");
            joined(&h.mini, "mini", &[&h.book, &air]);
            assert!(matches!(listed(&h.book, &mira.id), Some((None, 0, Some(HomeWait::Choose { .. }), false))), "let go: {let_go}");
        }
    }

    /// X127: a member that writes that the central host was replaced makes
    /// the teammates with a home wait. It gives no home and changes no
    /// access, and a term it writes for the central host lifts no wait: only
    /// the central host's own does.
    #[tokio::test]
    async fn a_member_that_says_the_central_host_was_replaced_makes_teammates_wait_and_no_more() {
        let (h, mira, _chat, _chats) = running_on_book().await;
        written_by_itself(&h.air, "referee", "mini", "replaced_by", serde_json::json!("air"));
        written_by_itself(&h.air, "referee", "mini", "since", serde_json::json!(now_ms() + 5));
        written_by_itself(&h.air, "teammate_home", &mira.id, "host", serde_json::json!("air"));
        written_by_itself(&h.air, "teammate_home", &mira.id, "epoch", serde_json::json!(5));
        // Read by book before the central host has it.
        h.book.apply_account(h.air.account_changes_for(&h.book.account_version()));
        assert_eq!((listed(&h.book, &mira.id).unwrap().3, matches!(h.book.list_team()[0].home_wait, Some(HomeWait::Choose { .. }))), (false, true));
        h.sync();
        for m in h.all() {
            assert_eq!(listed(m, &mira.id).map(|(home, n, wait, runs)| (home, n, matches!(wait, Some(HomeWait::Choose { .. })), runs)), Some((None, 0, true, false)));
        }
        let t = h.book.list_team().remove(0);
        assert_eq!((t.connectors, t.all_projects, t.max_sessions, t.spend_per_day), (vec!["linear".to_string()], true, Some(4), Some(20.0)));
    }

    /// X127: a record that the central host was replaced counts no more once
    /// it started a new term: the homes given then stay, on every host and
    /// after a restart, and nothing more is written while nothing changes,
    /// however often the Macs go back and forth.
    #[tokio::test]
    async fn homes_given_again_stay_given_however_often_the_macs_went_back_and_forth() {
        let (h, mira, _chat, _chats) = running_on_book().await;
        takes_over(&h.air, "mini");
        given_to_air_under(&h, &h.air, "air", &mira.id);
        joined(&h.mini, "mini", &[&h.book, &h.air]);
        takes_over(&h.book, "mini");
        joined(&h.book, "book", &[&h.air]);
        joined(&h.mini, "mini", &[&h.book, &h.air]);
        assert_eq!(runs(&h, &mira.id), Vec::<&str>::new());
        h.mini.move_teammate_home(&mira.id, "air", 0).unwrap();
        h.sync();
        confirm(&h.air, &mira.id, listed(&h.air, &mira.id).unwrap().1).unwrap();
        h.sync();
        // One more record, from a clock almost a day ahead: asked once more.
        let (name, count) = h.book.own_log().unwrap();
        let ahead = moonlet_proto::types::Stamp { ms: now_ms() + 23 * 3_600_000, n: 0, member: name };
        h.book.apply_account(vec![Change { stamp: ahead, seq: count + 1, kind: "referee".into(), id: "mini".into(), op: moonlet_proto::types::ChangeOp::Set { field: "replaced_by".into(), value: serde_json::json!("book") } }]);
        h.sync();
        assert_eq!(runs(&h, &mira.id), Vec::<&str>::new());
        h.mini.move_teammate_home(&mira.id, "air", 0).unwrap();
        h.sync();
        confirm(&h.air, &mira.id, listed(&h.air, &mira.id).unwrap().1).unwrap();
        h.sync();
        let wrote = h.all().map(|m| terms(m));
        h.sync();
        h.sync();
        assert_eq!((h.all().map(|m| terms(m)), runs(&h, &mira.id)), (wrote, vec!["air"]));
        for (n, name) in ["mini", "book", "air"].into_iter().enumerate() {
            let again = reopen(h._homes[n].path(), name);
            again.set_central_here(n == 0);
            again.sync_team();
            assert_eq!(again.list_team()[0].home.as_deref(), Some("air"), "{name}");
        }
    }

    /// X127: a record that the central host was replaced, dated almost a day
    /// ahead and at the highest count, makes the teammates wait once: the
    /// central host starts one new term, also over a restart, and the home
    /// given then counts on every Mac.
    #[tokio::test]
    async fn a_record_dated_ahead_that_the_central_host_was_replaced_asks_once() {
        for n in [0, u32::MAX] {
            let (mut h, mira, _chat, _chats) = running_on_book().await;
            let began = |m: &SessionManager| m.account_changes_for(&Default::default()).iter().filter(|c| c.stamp.member.starts_with("mini") && matches!(&c.op, moonlet_proto::types::ChangeOp::Set { field, .. } if field == "since") && c.kind == "referee").count();
            let before = began(&h.mini);
            let (name, count) = h.book.own_log().unwrap();
            let stamp = moonlet_proto::types::Stamp { ms: now_ms() + 23 * 3_600_000, n, member: name };
            h.book.apply_account(vec![Change { stamp, seq: count + 1, kind: "referee".into(), id: "mini".into(), op: moonlet_proto::types::ChangeOp::Set { field: "replaced_by".into(), value: serde_json::json!("book") } }]);
            h.sync();
            h.sync();
            assert_eq!(h.all().map(|m| (runs(&h, &mira.id).len(), matches!(m.list_team()[0].home_wait, Some(HomeWait::Choose { .. })))), [(0, true); 3]);
            h.mini = reopen(h._homes[0].path(), "mini");
            h.mini.set_central_here(true);
            h.mini.referee_permissions(None);
            h.mini.sync_team();
            h.sync();
            h.mini.move_teammate_home(&mira.id, "air", 0).unwrap();
            h.sync();
            confirm(&h.air, &mira.id, listed(&h.air, &mira.id).unwrap().1).unwrap();
            h.sync();
            h.sync();
            assert_eq!((began(&h.mini), runs(&h, &mira.id)), (before + 1, vec!["air"]), "count {n}");
            for m in h.all() {
                let t = m.list_team().remove(0);
                assert_eq!((t.home.as_deref(), t.home_wait), (Some("air"), None), "count {n}");
            }
        }
    }

    /// X127: the first link of a Mac that ran alone asks for nothing on
    /// either side, though it wrote later than the central host that it is
    /// one, and though its own account once changed its central host.
    #[tokio::test]
    async fn the_first_link_of_a_mac_with_an_account_of_its_own_makes_no_teammate_wait() {
        for changed in [false, true] {
            let (h, mira, chat, _chats) = running_on_book().await;
            let (_a, solo, _) = host("solo").await;
            solo.set_central_here(true);
            solo.referee_permissions(None);
            let (_b, old, _) = host("old").await;
            if changed {
                old.set_central_here(true);
                old.referee_permissions(None);
                joined(&old, "old", &[&solo]);
                takes_over(&solo, "old");
            }
            joined(&h.mini, "mini", &[&h.book, &h.air, &solo]);
            for m in h.all().into_iter().chain([&solo]) {
                assert_eq!(listed(m, &mira.id).map(|(home, n, wait, _)| (home, n, wait)), Some((Some("book".into()), 1, None)), "changed: {changed}");
            }
            assert_eq!((runs(&h, &mira.id), h.book.teammate_chat(&mira.id, Path::new("/opt/moonlet")).unwrap()), (vec!["book"], chat));
        }
    }

    /// X127: a central host whose worker id changed (link.json made again)
    /// goes on in its term: its homes carry over, once, and what is given
    /// later stays over a restart. A record that another host took its place
    /// under its former id still ends that term, once it has read it.
    #[tokio::test]
    async fn a_central_host_under_a_new_worker_id_keeps_its_homes_unless_it_was_replaced_before() {
        for replaced in [false, true] {
            let (h, mira, _chat, _chats) = running_on_book().await;
            if replaced {
                takes_over(&h.air, "mini");
                given_to_air_under(&h, &h.air, "air", &mira.id);
            }
            let start = || {
                let mini = reopen(h._homes[0].path(), "mini2");
                mini.set_central_here(true);
                mini.referee_permissions(None);
                joined(&mini, "mini2", &[&h.book, &h.air]);
                mini
            };
            let mini = start();
            for m in [&mini, &h.book, &h.air] {
                let t = m.list_team().remove(0);
                let is = (t.home.as_deref(), matches!(t.home_wait, Some(HomeWait::Choose { .. })), t.connectors.len());
                assert_eq!(is, if replaced { (None, true, 0) } else { (Some("book"), false, 1) }, "replaced: {replaced}");
            }
            let epoch = mini.list_team()[0].home_epoch;
            mini.move_teammate_home(&mira.id, "air", epoch).unwrap();
            joined(&mini, "mini2", &[&h.book, &h.air]);
            confirm(&h.air, &mira.id, listed(&h.air, &mira.id).unwrap().1).unwrap();
            drop(mini);
            let mini = start();
            for m in [&mini, &h.book, &h.air] {
                assert_eq!(m.list_team()[0].home.as_deref(), Some("air"), "after a restart, replaced: {replaced}");
            }
            assert_eq!(runs_on(&[&mini, &h.book, &h.air], &mira.id), 1);
        }
    }

    /// X127: a central host that comes back never having heard that a Mac took
    /// its place asks for every home, also when that Mac gave nothing itself
    /// but linked to a third one that did: nothing runs unasked on the home
    /// from before, and access taken away meanwhile stays away.
    #[tokio::test]
    #[ignore = "team sync is not ready yet"]
    async fn a_central_host_that_comes_back_asks_though_only_a_later_one_gave_something() {
        let bin = Path::new("/opt/moonlet");
        let h = hosts().await;
        let mira = hire(&h.air, "Mira");
        h.air.update_teammate(TeamUpdate { id: mira.id.clone(), connectors: Some(vec!["linear".into()]), ..Default::default() }, bin).unwrap();
        h.mini.set_team_sync(&ws(&h.mini), true).unwrap();
        h.sync();
        assert_eq!(runs(&h, &mira.id), ["air"]);
        // Mini is off: air takes over, gives nothing, and links to studio.
        takes_over(&h.air, "mini");
        let (_home, studio, _) = host("studio").await;
        studio.set_central_here(true);
        studio.referee_permissions(None);
        joined(&studio, "studio", &[&h.air]);
        studio.set_team_sync(&ws(&studio), true).unwrap();
        joined(&studio, "studio", &[&h.air]);
        studio.move_teammate_home(&mira.id, "studio", 0).unwrap();
        confirm(&studio, &mira.id, listed(&studio, &mira.id).unwrap().1).unwrap();
        studio.update_teammate(TeamUpdate { id: mira.id.clone(), connectors: Some(vec![]), ..Default::default() }, bin).unwrap();
        joined(&studio, "studio", &[&h.air]);
        assert!(studio.list_team()[0].runs_here && !h.air.list_team()[0].runs_here);
        // Mini is back, and never heard of any of it.
        joined(&h.mini, "mini", &[&h.air, &h.book]);
        for m in h.all() {
            let t = m.list_team().remove(0);
            assert_eq!((matches!(t.home_wait, Some(HomeWait::Choose { .. })), t.runs_here, t.connectors.len()), (true, false, 0));
        }
    }

    /// X127: a Mac on which the user chose no central host, and then the same
    /// one again, makes every teammate with a home wait once, though it gave
    /// nothing meanwhile. Given again, the homes stay.
    #[tokio::test]
    async fn choosing_no_central_host_and_the_same_one_again_asks_for_every_home_once() {
        let (h, mira, _chat, _chats) = running_on_book().await;
        takes_over(&h.air, "mini");
        joined(&h.mini, "mini", &[&h.air, &h.book]);
        assert_eq!(h.all().map(|m| matches!(m.list_team()[0].home_wait, Some(HomeWait::Choose { .. }))), [true; 3]);
        h.mini.move_teammate_home(&mira.id, "book", 0).unwrap();
        h.sync();
        confirm(&h.book, &mira.id, listed(&h.book, &mira.id).unwrap().1).unwrap();
        h.sync();
        assert_eq!(runs(&h, &mira.id), ["book"]);
        for (n, name) in ["mini", "book", "air"].into_iter().enumerate() {
            let m = reopen(h._homes[n].path(), name);
            m.set_central_here(n == 0);
            m.sync_team();
            assert_eq!(m.list_team()[0].home_wait, None, "{name} after a restart");
        }
    }

    /// X127: where team sync was never on, or the central host says it is
    /// off, nothing asks, stops or changes: alone, linked, as another host
    /// becomes the central host, as the Macs come back to the one before and
    /// after a restart, each teammate stays as it was on its host, its chat
    /// goes on with the same agent, and the account hears nothing of it.
    #[tokio::test]
    async fn with_team_sync_never_on_no_change_of_central_host_touches_a_teammate_or_its_chat() {
        let bin = Path::new("/opt/moonlet");
        for says_off in [false, true] {
            let (home, solo, _) = host("solo").await;
            solo.set_central_here(true);
            solo.referee_permissions(None);
            let h = hosts().await;
            let on = [&solo, &h.mini, &h.air];
            let mut chats = Vec::new();
            for (m, name) in on.into_iter().zip(["Mira", "Noa", "Ida"]) {
                let id = hire(m, name).id;
                m.update_teammate(TeamUpdate { id: id.clone(), connectors: Some(vec!["linear".into()]), routines: Some(vec![routine("Stand-up", "9:00")]), ..Default::default() }, bin).unwrap();
                let chat = m.teammate_chat(&id, bin).unwrap();
                wait_until("its agent starts", || starts(m, &id).len() == 1).await;
                chats.push((id, chat));
            }
            let agents = || on.iter().zip(&chats).map(|(m, (id, chat))| (m.terminals.list().iter().find(|i| i.id == *chat).and_then(|i| i.pid), starts(m, id).len())).collect::<Vec<_>>();
            let rows = |m: &SessionManager| m.list_team().iter().map(|t| serde_json::to_value(t).unwrap()).collect::<Vec<_>>();
            let was = (on.map(|m| rows(m)), agents());
            assert!(was.1.iter().all(|(pid, starts)| pid.is_some() && *starts == 1));
            let same = |when: &str| {
                assert_eq!((on.map(|m| rows(m)), agents()), was, "{when}, says off: {says_off}");
                assert!(on.iter().all(|m| m.list_team().iter().all(|t| m.runs_here(t).is_ok() && t.home_wait.is_none())), "{when}");
                for m in on {
                    let told: Vec<String> = m.account_changes_for(&Default::default()).into_iter().map(|c| c.kind).filter(|k| k.starts_with("team") && k != "team_sync" || k == "routine").collect();
                    assert_eq!(told, Vec::<String>::new(), "{when}");
                }
            };
            solo.sync_team();
            same("alone");
            if says_off {
                h.mini.set_team_sync(&ws(&h.mini), false).unwrap();
            }
            joined(&h.mini, "mini", &[&h.air, &h.book, &solo]);
            same("linked");
            takes_over(&h.air, "mini");
            joined(&h.air, "air", &[&h.book, &solo]);
            same("another central host");
            joined(&h.mini, "mini", &[&h.air, &h.book, &solo]);
            written_by_itself(&h.book, "referee", "mini", "replaced_by", serde_json::json!("air"));
            joined(&h.mini, "mini", &[&h.air, &h.book, &solo]);
            same("back at the one before");
            for (m, dir, name) in [(&solo, home.path(), "solo"), (&h.mini, h._homes[0].path(), "mini"), (&h.air, h._homes[2].path(), "air")] {
                let again = reopen(dir, name);
                again.set_central_here(name == "mini");
                again.sync_team();
                assert_eq!(rows(&again), rows(m), "{name} after a restart");
                assert!(again.list_team().iter().all(|t| again.runs_here(t).is_ok()), "{name} after a restart");
            }
        }
    }

    /// X127: a teammate's access never set counts as at a hire once its home
    /// moves: a value the new home wrote before, which did not count then,
    /// does not count by the move.
    #[tokio::test]
    async fn an_access_value_never_set_goes_with_a_move_too() {
        let h = hosts().await;
        switch(&h, true);
        h.sync();
        let mira = hire(&h.book, "Mira");
        h.sync();
        written_by_itself(&h.air, "teammate_access", &mira.id, "connectors", serde_json::json!(["linear"]));
        written_by_itself(&h.air, "teammate_access", &mira.id, "chat_mode", serde_json::json!("auto"));
        h.sync();
        h.mini.move_teammate_home(&mira.id, "air", 1).unwrap();
        h.sync();
        for m in h.all() {
            let t = m.list_team().remove(0);
            assert_eq!((t.home.as_deref(), t.connectors, t.chat_mode.as_deref()), (Some("air"), vec![], Some("manual")));
        }
    }

    /// X127: a pause stays as the user gives a home under a new central host:
    /// a resume from before counts no more, one the chosen home made in an
    /// earlier time as the home neither. The user resumes it by hand.
    #[tokio::test]
    #[ignore = "team sync is not ready yet"]
    async fn a_pause_stays_as_a_home_is_given_and_a_resume_from_before_counts_no_more() {
        let (h, mira, _chat, _chats) = running_on_book().await;
        h.air.pause_on_log(&mira.id).unwrap();
        h.sync();
        h.book.resume_on_log(&mira.id).unwrap();
        h.sync();
        assert!(!h.air.list_team()[0].paused);
        let (_home, studio) = new_central(&h).await;
        studio.set_team_sync(&ws(&h.book), true).unwrap();
        sync_with(&studio, &h);
        for (n, to) in [(0, "air"), (2, "book")] {
            studio.move_teammate_home(&mira.id, to, n).unwrap();
            sync_with(&studio, &h);
            for m in [&studio, &h.book, &h.air] {
                assert!(m.list_team()[0].paused, "on {to}");
            }
        }
        confirm(&h.book, &mira.id, 3).unwrap();
        h.book.resume_on_log(&mira.id).unwrap();
        sync_with(&studio, &h);
        assert!(!h.air.list_team()[0].paused);
    }

    /// X127: a pause made elsewhere stops the turn a chat still ends while
    /// its teammate waits for a home, and drops what waited.
    #[tokio::test]
    async fn a_pause_stops_the_turn_of_a_chat_whose_teammate_waits_for_a_home() {
        let h = hosts().await;
        let mira = h.book.hire_teammate(TeamHire { workspace: ws(&h.book), name: "Mira".into(), role: "CTO".into(), instructions: "run a command".into(), ..Default::default() }).unwrap();
        switch(&h, true);
        h.sync();
        let chat = h.book.teammate_chat(&mira.id, Path::new("/opt/moonlet")).unwrap();
        let chats = h.book.chats.get().unwrap().clone();
        wait_until("the chat asks", || chats.state(chat).unwrap().pending.len() == 1).await;
        takes_over(&h.air, "mini");
        joined(&h.air, "air", &[&h.book, &h.mini]);
        chats.send(chat, "and then this", &[]).unwrap();
        h.air.pause_on_log(&mira.id).unwrap();
        joined(&h.air, "air", &[&h.book, &h.mini]);
        wait_until("its turn stops", || chats.state(chat).unwrap().pending.is_empty()).await;
        assert_eq!(chats.state(chat).unwrap().queued.len(), 0);
    }

    /// X127: a chat whose teammate waits for a home ends its turn, then its
    /// agent stops. What is sent to it stays in its queue, and goes to it once the
    /// user gave it a home there again and confirmed it.
    #[tokio::test]
    async fn a_running_chat_ends_its_turn_and_keeps_its_messages_until_its_home_is_given() {
        let h = hosts().await;
        let bin = Path::new("/opt/moonlet");
        // The stand-in agent asks to run a command when told to, so the
        // chat's first turn stays open.
        let mira = h.book.hire_teammate(TeamHire { workspace: ws(&h.book), name: "Mira".into(), role: "CTO".into(), instructions: "run a command".into(), ..Default::default() }).unwrap();
        switch(&h, true);
        h.sync();
        let chat = h.book.teammate_chat(&mira.id, bin).unwrap();
        let chats = h.book.chats.get().unwrap().clone();
        wait_until("the chat asks", || chats.state(chat).unwrap().pending.len() == 1).await;
        let queued = || chats.state(chat).unwrap().queued.iter().map(|q| q.text.clone()).collect::<Vec<_>>();
        let agent = || h.book.terminals.list().iter().find(|i| i.id == chat).and_then(|i| i.pid);

        takes_over(&h.air, "mini");
        joined(&h.air, "air", &[&h.book, &h.mini]);
        assert_eq!(listed(&h.book, &mira.id), waits(false));
        assert!(agent().is_some(), "its turn goes on");
        chats.send(chat, "and then this", &[]).unwrap();
        let ask = chats.state(chat).unwrap().pending[0].id.clone();
        chats.permission(chat, &ask, "deny", Some("end the turn"), None, None).unwrap();
        wait_until("its agent stops", || agent().is_none()).await;
        assert_eq!((chats.state(chat).unwrap().status.as_str(), queued()), ("done", vec!["and then this".to_string()]));
        chats.send(chat, "and this", &[]).unwrap();
        assert_eq!((agent(), queued()), (None, vec!["and then this".to_string(), "and this".to_string()]));

        h.air.move_teammate_home(&mira.id, "book", 0).unwrap();
        joined(&h.air, "air", &[&h.book, &h.mini]);
        assert_eq!((agent(), queued().len()), (None, 2), "until the user confirms it");
        assert_eq!(confirm(&h.book, &mira.id, 2).unwrap().chat, Some(chat));
        let told = || std::fs::read_to_string(h.book.team_root().join(&mira.id).join("claude-user")).unwrap();
        wait_until("it is sent both, in order", || told().find("and then this").is_some_and(|at| told()[at..].contains("and this"))).await;
        assert!(agent().is_some());
    }

    /// X127: with the home given to one host, a second one asked for at once
    /// is refused, with where the teammate runs, and replaces nothing.
    #[tokio::test]
    #[ignore = "team sync is not ready yet"]
    async fn a_second_host_asked_for_at_once_is_refused_with_where_it_runs() {
        let (h, mira, _chat, _chats) = running_on_book().await;
        let (_home, studio) = new_central(&h).await;
        studio.move_teammate_home(&mira.id, "air", 0).unwrap();
        assert_eq!(studio.move_teammate_home(&mira.id, "book", 0).unwrap_err().to_string(), "Mira is already given to Air");
        studio.move_teammate_home(&mira.id, "air", 0).unwrap();
        sync_with(&studio, &h);
        assert_eq!((listed(&h.air, &mira.id), listed(&h.book, &mira.id)), (Some((Some("air".into()), 2, Some(HomeWait::Confirm), false)), None));
    }

    /// X127: the central host is off for good, a member takes over and the
    /// user gives the homes there; days later the old one comes back with its
    /// own state, still taking itself for the central host. Until it is
    /// linked it goes on as it was. Once linked, none of its homes, access or
    /// resumes counts, no teammate runs twice, and its edit is not lost.
    #[tokio::test]
    async fn a_central_host_that_comes_back_after_another_took_over_runs_nothing_given_elsewhere_once_linked() {
        let (h, mira, _chat, _chats) = running_on_book().await;
        let bin = Path::new("/opt/moonlet");
        let noa = hire(&h.mini, "Noa");
        h.sync();
        takes_over(&h.air, "mini");
        joined(&h.air, "air", &[&h.book]);
        assert_eq!((listed(&h.book, &mira.id), listed(&h.book, &noa.id)), (waits(false), waits(true)));
        h.air.move_teammate_home(&mira.id, "book", 0).unwrap();
        h.air.move_teammate_home(&noa.id, "book", 0).unwrap();
        h.air.pause_on_log(&noa.id).unwrap();
        joined(&h.air, "air", &[&h.book]);
        confirm(&h.book, &mira.id, 2).unwrap();
        confirm(&h.book, &noa.id, 2).unwrap();
        assert_eq!((runs(&h, &mira.id), runs(&h, &noa.id)), (vec!["book"], vec!["mini", "book"]));

        // Back, and not linked yet: it moves, widens, pauses and resumes.
        h.mini.move_teammate_home(&mira.id, "mini", 1).unwrap();
        confirm(&h.mini, &mira.id, 2).unwrap();
        h.mini.update_teammate(TeamUpdate { id: noa.id.clone(), instructions: Some("Review every PR.".into()), connectors: Some(vec!["linear".into()]), ..Default::default() }, bin).unwrap();
        h.mini.pause_on_log(&noa.id).unwrap();
        h.mini.resume_on_log(&noa.id).unwrap();
        assert_eq!((runs(&h, &mira.id), runs(&h, &noa.id)), (vec!["mini", "book"], vec!["mini", "book"]));

        joined(&h.air, "air", &[&h.book, &h.mini]);
        assert_eq!((runs(&h, &mira.id), runs(&h, &noa.id)), (vec!["book"], vec!["book"]));
        for m in h.all() {
            assert_eq!(listed(m, &mira.id).map(|(home, n, wait, _)| (home, n, wait)), Some((Some("book".into()), 2, None)));
            let t = m.list_team().into_iter().find(|t| t.id == noa.id).unwrap();
            assert_eq!((t.home_epoch, t.connectors, t.paused, t.instructions.as_str()), (2, vec![], true, "Review every PR."));
        }
    }

    /// X127: without a word on team sync a let go, a pause and access
    /// narrowed on another host still count on each.
    #[tokio::test]
    #[ignore = "team sync is not ready yet"]
    async fn a_let_go_a_pause_and_narrower_access_count_without_a_word_on_team_sync() {
        let (h, mira, _chat, _chats) = running_on_book().await;
        let noa = hire(&h.book, "Noa");
        h.sync();
        h.mini.update_on_log(&mira.id, &fields(serde_json::json!({ "connectors": [] })), Some(true), None).unwrap();
        h.mini.let_go_teammate(&noa.id).unwrap();
        let (_home, studio) = new_central(&h).await;
        assert_eq!(listed(&h.book, &noa.id), waits(false));
        studio.apply_account(h.mini.account_changes_for(&studio.account_version()));
        sync_with(&studio, &h);
        for m in [&studio, &h.book, &h.air] {
            let team: Vec<_> = m.list_team().into_iter().map(|t| (t.id, t.connectors, t.paused)).collect();
            assert_eq!(team, [(mira.id.clone(), vec![], true)]);
        }
        // Let go in the gap, on any host: final on every one.
        h.air.let_go_teammate(&mira.id).unwrap();
        sync_with(&studio, &h);
        assert_eq!([&studio, &h.book, &h.air].map(|m| m.list_team()), [vec![], vec![], vec![]]);
        assert_eq!(titles(&h.book), Vec::<String>::new());
    }

    /// X127: a host that was away for the whole time team sync was on lists a
    /// teammate that was moved to it meanwhile, waiting for the user there.
    #[tokio::test]
    async fn a_teammate_moved_to_a_host_that_missed_that_team_sync_was_on_waits_there() {
        let h = hosts().await;
        let mira = hire(&h.book, "Mira");
        switch(&h, true);
        link(&h, &h.book);
        h.mini.move_teammate_home(&mira.id, "air", 1).unwrap();
        switch(&h, false);
        h.sync();
        assert_eq!((listed(&h.air, &mira.id), listed(&h.book, &mira.id)), (Some((Some("air".into()), 2, Some(HomeWait::Confirm), false)), None));
        confirm(&h.air, &mira.id, 2).unwrap();
        assert_eq!(runs(&h, &mira.id), ["air"]);
    }

    /// X127: a confirmation is of the access its card showed: changed
    /// meanwhile, it is refused, and the user confirms what it is now.
    #[tokio::test]
    async fn a_confirmation_goes_with_the_access_it_was_shown() {
        let (h, mira, _chat, _chats) = running_on_book().await;
        h.mini.move_teammate_home(&mira.id, "air", 1).unwrap();
        h.sync();
        let shown = h.air.list_team()[0].home_access();
        assert_eq!(shown.connectors, ["linear"]);
        h.mini.update_on_log(&mira.id, &fields(serde_json::json!({ "connectors": ["linear", "notion"] })), None, None).unwrap();
        h.sync();
        let refused = h.air.confirm_teammate_home(&mira.id, 2, &shown).unwrap_err();
        assert!(refused.is::<crate::team::StaleHome>(), "{refused}");
        assert_eq!(runs(&h, &mira.id), Vec::<&str>::new());
        confirm(&h.air, &mira.id, 2).unwrap();
        assert_eq!(runs(&h, &mira.id), ["air"]);
    }

    /// The hosts that run teammate `id`, by name.
    fn runs(h: &Hosts, id: &str) -> Vec<&'static str> {
        h.all().into_iter().zip(["mini", "book", "air"]).filter(|(m, _)| m.list_team().iter().any(|t| t.id == id && m.runs_here(t).is_ok())).map(|(_, n)| n).collect()
    }

    /// Only the central host and member `m` hear of each other.
    fn link(h: &Hosts, m: &SessionManager) {
        for _ in 0..2 {
            m.exchange_with(&h.mini, None);
        }
    }

    /// X127: a let go or a move made while team sync was on counts on a host
    /// that was away meanwhile and finds it off as before: the teammate
    /// leaves it. One it hired since, which the log never held, stays.
    #[tokio::test]
    async fn a_let_go_or_a_move_counts_on_a_home_that_missed_that_team_sync_was_on() {
        for moved in [false, true] {
            let (h, mira, _chat, _chats) = running_on_book().await;
            switch(&h, false);
            h.sync();
            let noa = hire(&h.book, "Noa");
            switch(&h, true);
            if moved {
                h.mini.move_home(&mira.id, "air", 1).unwrap();
                link(&h, &h.air);
                confirm(&h.air, &mira.id, 2).unwrap();
            } else {
                h.mini.let_go_teammate(&mira.id).unwrap();
            }
            switch(&h, false);
            h.sync();
            assert_eq!(runs(&h, &mira.id), if moved { vec!["air"] } else { vec![] });
            assert_eq!(h.book.list_team().into_iter().map(|t| t.id).collect::<Vec<_>>(), [noa.id.clone()]);
            assert_eq!(titles(&h.book), Vec::<String>::new());
            assert_eq!(runs(&h, &noa.id), ["book"]);
        }
    }

    /// X127: a host whose account starts anew keeps the teammates it runs, and
    /// no other host's; one that waits for the user's confirmation there
    /// waits on.
    #[tokio::test]
    async fn a_host_with_a_new_account_keeps_the_teammates_it_runs_and_a_home_that_waits() {
        let (h, mira, _chat, _chats) = running_on_book().await;
        let noa = hire(&h.air, "Noa");
        h.sync();
        h.mini.move_teammate_home(&noa.id, "mini", 1).unwrap();
        h.mini.move_teammate_home(&noa.id, "air", 2).unwrap();
        h.sync();
        for (n, name, id, runs) in [(1, "book", &mira.id, true), (2, "air", &noa.id, false)] {
            std::fs::remove_file(h._homes[n].path().join("account.json")).unwrap();
            let m = again(&h, n, name);
            m.set_central_here(true);
            m.referee_permissions(None);
            m.sync_team();
            assert_eq!(m.list_team().iter().map(|t| (&t.id, m.runs_here(t).is_ok())).collect::<Vec<_>>(), [(id, runs)], "{name}");
        }
    }

    /// X127: however a host learns that a teammate's home is on it by a
    /// move, away and back here, the teammate waits there for the user's
    /// confirmation: at home on it before, with team sync off again, in a team
    /// that could not be saved until then, or after a restart.
    #[tokio::test]
    async fn a_home_that_moved_away_and_back_unheard_waits_for_the_users_confirmation() {
        for how in ["missed", "missed, and saved later", "saved later", "a restart"] {
            let (h, mira, _chat, _chats) = running_on_book().await;
            let away_and_back = || {
                h.mini.move_home(&mira.id, "air", 1).unwrap();
                h.mini.move_home(&mira.id, "book", 2).unwrap();
            };
            if how != "saved later" {
                switch(&h, false);
                h.sync();
            }
            let blocked = (how.contains("saved later") || how == "a restart").then(|| not_saved(&h, 1));
            switch(&h, true);
            away_and_back();
            let mut book = h.book.clone();
            switch(&h, false);
            h.sync();
            drop(blocked);
            if how == "a restart" {
                book = again(&h, 1, "book");
            }
            book.save_team_again();
            let t = book.list_team().remove(0);
            assert_eq!((t.home_epoch, t.home_wait, t.runs_here, t.chat), (3, Some(HomeWait::Confirm), false, None), "{how}");
            assert_eq!(titles(&h.book), Vec::<String>::new(), "{how}");
            assert_eq!(book.teammate_chat(&mira.id, Path::new("/opt/moonlet")).unwrap_err().to_string(), "Mira waits for your confirmation on this Mac");
            assert!(confirm(&book, &mira.id, 3).unwrap().runs_here, "{how}");
            book.sync_team();
            assert!(book.list_team()[0].runs_here, "{how}");
        }
    }

    /// X127: a teammate let go on its own host while team sync was off is let
    /// go everywhere once it is on again, whatever home the log gives it by
    /// then: another host, or none, as under a new central host.
    #[tokio::test]
    async fn a_let_go_made_while_team_sync_was_off_is_final_whatever_home_the_log_gives() {
        for moved in [true, false] {
            let (h, mira, _chat, _chats) = running_on_book().await;
            switch(&h, false);
            h.sync();
            h.book.let_go_teammate(&mira.id).unwrap();
            if moved {
                switch(&h, true);
                h.mini.move_home(&mira.id, "air", 1).unwrap();
                link(&h, &h.air);
                assert_eq!(h.air.list_team()[0].home.as_deref(), Some("air"));
                h.sync();
                assert_eq!(h.all().map(|m| m.list_team()), [vec![], vec![], vec![]]);
            } else {
                let (_home, studio) = new_central(&h).await;
                studio.set_team_sync(&ws(&h.book), true).unwrap();
                sync_with(&studio, &h);
                assert_eq!([&studio, &h.book, &h.air].map(|m| m.list_team()), [vec![], vec![], vec![]]);
            }
        }
    }

    /// X127: what was changed on a home while team sync was off counts once it
    /// is on again, also when that host heard in between that the teammate
    /// moved, over a restart too: texts, routines and a pause, never access.
    /// It is written once: what is changed later stays.
    #[tokio::test]
    async fn what_was_changed_on_a_home_before_it_heard_of_the_move_counts_once_team_sync_is_on_again() {
        let bin = Path::new("/opt/moonlet");
        let (mut h, mira, _chat, _chats) = running_on_book().await;
        switch(&h, false);
        h.sync();
        h.book.update_teammate(TeamUpdate { id: mira.id.clone(), instructions: Some("Mine.".into()), routine: Some(routine("Retro", "16:00")), paused: Some(true), edits_team: Some(true), ..Default::default() }, bin).unwrap();
        switch(&h, true);
        h.mini.move_home(&mira.id, "air", 1).unwrap();
        link(&h, &h.air);
        confirm(&h.air, &mira.id, 2).unwrap();
        switch(&h, false);
        h.sync();
        assert_eq!((h.book.list_team(), runs(&h, &mira.id)), (vec![], vec!["air"]));
        h.book = again(&h, 1, "book");
        switch(&h, true);
        h.sync();
        let shown = |m: &SessionManager| m.list_team().into_iter().map(|t| (t.instructions, t.routines.into_iter().map(|r| r.name).collect::<Vec<_>>(), t.paused, t.edits_team)).collect::<Vec<_>>();
        for m in h.all() {
            assert_eq!(shown(m), [("Mine.".to_string(), vec!["Retro".to_string()], true, false)]);
        }
        h.air.update_teammate(TeamUpdate { id: mira.id.clone(), instructions: Some("Later.".into()), paused: Some(false), ..Default::default() }, bin).unwrap();
        for on in [false, true] {
            switch(&h, on);
            h.sync();
        }
        for m in h.all() {
            assert_eq!(shown(m), [("Later.".to_string(), vec!["Retro".to_string()], false, false)]);
        }
    }

    /// X127: a teammate that moved away does not run on the old home either
    /// while that host cannot save what it needs to take the team, here a new
    /// id for a routine made while team sync was off. Its chat ends, its own
    /// edits stay, and once the team can be saved it is taken by itself.
    #[tokio::test]
    async fn a_teammate_that_moved_does_not_run_on_a_host_that_cannot_take_the_team_yet() {
        let (h, mira, _chat, _chats) = running_on_book().await;
        switch(&h, false);
        h.sync();
        h.book.update_teammate(TeamUpdate { id: mira.id.clone(), instructions: Some("Review every PR.".into()), routine: Some(routine("Retro", "16:00")), ..Default::default() }, Path::new("/opt/moonlet")).unwrap();
        switch(&h, true);
        h.mini.move_home(&mira.id, "air", 1).unwrap();
        link(&h, &h.air);
        confirm(&h.air, &mira.id, 2).unwrap();
        let blocked = not_saved(&h, 1);
        h.sync();
        assert_eq!((runs(&h, &mira.id), titles(&h.book)), (vec!["air"], vec![]));
        assert_eq!(h.book.teammate_chat(&mira.id, Path::new("/opt/moonlet")).unwrap_err().to_string(), "Mira does not run on this Mac any more");
        drop(blocked);
        h.book.save_team_again();
        h.sync();
        for m in h.all() {
            let t = m.list_team().remove(0);
            assert_eq!((t.home.as_deref(), t.instructions.as_str(), t.routines.len()), (Some("air"), "Review every PR.", 1));
        }
        assert_eq!(runs(&h, &mira.id), ["air"]);
    }

    /// X127: a host reads its team again as its new central host names
    /// itself, here one with no word on team sync: the teammates that had a
    /// home wait, and an edit right after is refused for that, or as that team
    /// cannot be saved: never taken and lost.
    #[tokio::test]
    async fn an_edit_right_after_a_new_central_host_named_itself_is_refused() {
        for saves in [true, false] {
            let (h, mira, _chat, _chats) = running_on_book().await;
            let ivy = hire(&h.mini, "Ivy");
            h.sync();
            let listed = |m: &SessionManager| m.list_team().into_iter().map(|t| (t.id, t.connectors)).collect::<Vec<_>>();
            assert_eq!(listed(&h.book), [(mira.id.clone(), vec!["linear".to_string()]), (ivy.id.clone(), vec![])]);
            let blocked = (!saves).then(|| not_saved(&h, 1));
            let (_home, studio, _) = host("studio").await;
            studio.set_central_here(true);
            studio.referee_permissions(None);
            h.book.set_central_here(false);
            h.book.set_central_account(None);
            h.book.exchange_with(&studio, Some("studio"));
            let took = h.book.update_teammate(TeamUpdate { id: mira.id.clone(), connectors: Some(vec![]), ..Default::default() }, Path::new("/opt/moonlet"));
            drop(blocked);
            h.book.save_team_again();
            if saves {
                assert_eq!(took.unwrap_err().to_string(), "Mira waits: choose where it runs. Last on MacBook.");
            } else {
                assert_eq!(took.unwrap_err().to_string(), "this Mac cannot take the team from the account yet, so nothing was changed; try again");
            }
            assert_eq!(listed(&h.book), [(mira.id.clone(), vec!["linear".to_string()]), (ivy.id.clone(), vec![])]);
        }
    }

    /// X127: a team that could not be saved is taken again without offering
    /// over what another host changed since.
    #[tokio::test]
    async fn a_team_taken_again_after_a_failed_save_keeps_what_another_host_changed_since() {
        let (h, mira, _chat, _chats) = running_on_book().await;
        switch(&h, false);
        h.sync();
        h.book.update_teammate(TeamUpdate { id: mira.id.clone(), instructions: Some("Mine.".into()), ..Default::default() }, Path::new("/opt/moonlet")).unwrap();
        switch(&h, true);
        let blocked = not_saved(&h, 1);
        h.sync();
        assert_eq!(h.air.list_team()[0].instructions, "Mine.");
        h.air.update_teammate(TeamUpdate { id: mira.id.clone(), instructions: Some("Later.".into()), ..Default::default() }, Path::new("/opt/moonlet")).unwrap();
        h.sync();
        drop(blocked);
        h.book.save_team_again();
        h.sync();
        for m in h.all() {
            assert_eq!(m.list_team()[0].instructions, "Later.");
        }
    }

    /// The host kept in `dir` as its daemon starts again, not linked yet.
    fn reopen(dir: &Path, name: &str) -> Arc<SessionManager> {
        let m = SessionManager::load(dir.join("state.json"), dir.join("worktrees"), TerminalManager::new(dir.join("t.sock"), Default::default()));
        m.attach_account(dir.join("account.json"), name).unwrap();
        m
    }

    /// Host `n` as it is after its daemon started again.
    fn again(h: &Hosts, n: usize, name: &str) -> Arc<SessionManager> {
        let m = reopen(h._homes[n].path(), name);
        m.set_central_account(Some("mini".into()));
        m.sync_team();
        m
    }

    /// X127: what a host wrote to the log while it could not save its own
    /// team counts as taken from there: an edit made on it afterwards with
    /// team sync off counts once it is on again, over a restart too, and
    /// what another host changed since stays.
    #[tokio::test]
    async fn what_a_host_wrote_while_its_team_could_not_be_saved_counts_as_taken() {
        let bin = Path::new("/opt/moonlet");
        let says = |text: &str, id: &str| TeamUpdate { id: id.into(), instructions: Some(text.into()), ..Default::default() };
        for restarts in [false, true] {
            let mut h = hosts().await;
            let mira = hire(&h.book, "Mira");
            let blocked = not_saved(&h, 1);
            for on in [true, false] {
                switch(&h, on);
                h.sync();
            }
            drop(blocked);
            if restarts {
                h.book = again(&h, 1, "book");
            }
            h.book.update_teammate(says("Mine.", &mira.id), bin).unwrap();
            let blocked = not_saved(&h, 1);
            switch(&h, true);
            h.sync();
            for m in h.all() {
                assert_eq!(m.list_team()[0].instructions, "Mine.", "restarts: {restarts}");
            }
            h.air.update_teammate(says("Later.", &mira.id), bin).unwrap();
            h.sync();
            switch(&h, false);
            h.sync();
            drop(blocked);
            switch(&h, true);
            h.sync();
            for m in h.all() {
                assert_eq!(m.list_team()[0].instructions, "Later.", "restarts: {restarts}");
            }
        }
    }

    /// X127: with team sync on and not taken here yet, because the team or
    /// its routines' new ids cannot be saved, an edit and a let go are
    /// refused and change nothing; once it can be saved they take the team
    /// first and go through the log.
    #[tokio::test]
    async fn an_edit_on_a_host_that_has_not_taken_team_sync_yet_takes_it_first_or_is_refused() {
        let bin = Path::new("/opt/moonlet");
        for numbered in [false, true] {
            let (h, mira, _chat, _chats) = running_on_book().await;
            switch(&h, false);
            h.sync();
            if numbered {
                h.book.update_teammate(TeamUpdate { id: mira.id.clone(), routines: Some(vec![routine("Stand-up", "9:00")]), ..Default::default() }, bin).unwrap();
            }
            switch(&h, true);
            let blocked = not_saved(&h, 1);
            h.sync();
            let edit = TeamUpdate { id: mira.id.clone(), instructions: Some("Review every PR.".into()), ..Default::default() };
            let refused = "this Mac cannot take the team from the account yet, so nothing was changed; try again";
            assert_eq!(h.book.update_teammate(edit.clone(), bin).unwrap_err().to_string(), refused);
            assert_eq!(h.book.let_go_teammate(&mira.id).unwrap_err().to_string(), refused);
            assert_eq!(h.book.hire_teammate(TeamHire { workspace: ws(&h.book), name: "Noa".into(), role: "QA".into(), ..Default::default() }).unwrap_err().to_string(), refused);
            assert_eq!(h.book.list_team().into_iter().map(|t| (t.id, t.instructions)).collect::<Vec<_>>(), [(mira.id.clone(), String::new())]);
            drop(blocked);
            h.book.update_teammate(edit, bin).unwrap();
            h.sync();
            for m in h.all() {
                assert_eq!(m.list_team()[0].instructions, "Review every PR.");
            }
        }
    }

    /// X127: a routine's id from before the host took team sync, as an app
    /// still shows it, names the same routine for an edit and a delete that
    /// come as it takes it; when it last ran stays.
    #[tokio::test]
    async fn a_routine_changed_by_its_id_from_before_team_sync_is_changed_as_the_host_takes_it() {
        let bin = Path::new("/opt/moonlet");
        for (how, left) in [("edit", &["10:00"][..]), ("list", &["10:00"]), ("delete", &[])] {
            let (h, mira, _chat, _chats) = running_on_book().await;
            switch(&h, false);
            h.sync();
            let id = mira.id.clone();
            h.book.update_teammate(TeamUpdate { id: id.clone(), routines: Some(vec![routine("Stand-up", "9:00")]), ..Default::default() }, bin).unwrap();
            let shown = h.book.list_team()[0].routines[0].id.clone();
            h.book.team.routine_ran(&id, &shown, 1_234).unwrap();
            switch(&h, true);
            let blocked = not_saved(&h, 1);
            h.sync();
            drop(blocked);
            let later = moonlet_proto::types::Routine { id: shown.clone(), ..routine("Stand-up", "10:00") };
            let req = match how {
                "edit" => TeamUpdate { id, routine: Some(later), ..Default::default() },
                "list" => TeamUpdate { id, routines: Some(vec![later]), ..Default::default() },
                _ => TeamUpdate { id, delete_routine: Some(shown), ..Default::default() },
            };
            h.book.update_teammate(req, bin).unwrap_or_else(|e| panic!("{how}: {e}"));
            h.sync();
            for m in h.all() {
                let at: Vec<_> = m.list_team()[0].routines.iter().map(|r| r.when.clone()).collect();
                assert_eq!(at, left.iter().map(|at| moonlet_proto::types::RoutineWhen::Schedule { at: at.to_string() }).collect::<Vec<_>>(), "{how}");
            }
            assert!(h.book.list_team()[0].routines.iter().all(|r| r.last_ran == Some(1_234)), "{how}");
        }
    }

    async fn wait_until(what: &str, check: impl Fn() -> bool) {
        for _ in 0..250 {
            if check() {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        panic!("{what}");
    }

    /// The lines teammate `id`'s stand-in Claude wrote on host `m`, one
    /// for each start, with its arguments.
    fn starts(m: &SessionManager, id: &str) -> Vec<String> {
        let text = std::fs::read_to_string(m.team_root().join(id).join("claude-args")).unwrap_or_default();
        text.lines().map(String::from).collect()
    }

    /// Hosts with team sync on, `book` the home of Mira, whose chat runs
    /// there with the `linear` connector.
    async fn running_on_book() -> (Hosts, Teammate, TerminalId, Arc<crate::chat::runtime::ChatManager>) {
        let h = hosts().await;
        let bin = Path::new("/opt/moonlet");
        let mira = hire(&h.book, "Mira");
        h.book.update_teammate(TeamUpdate { id: mira.id.clone(), connectors: Some(vec!["linear".into()]), ..Default::default() }, bin).unwrap();
        h.mini.set_team_sync(&ws(&h.mini), true).unwrap();
        h.sync();
        let chat = h.book.teammate_chat(&mira.id, bin).unwrap();
        let chats = h.book.chats.get().unwrap().clone();
        wait_until("its agent starts", || starts(&h.book, &mira.id).len() == 1).await;
        (h, mira, chat, chats)
    }

    /// X127 (decision 6): as team sync turns on, a chat running on a
    /// member for its own teammate stops while the central host has not
    /// confirmed that member's claim, and none is left running unlisted;
    /// once confirmed, its chat starts again there.
    #[tokio::test]
    async fn a_chat_running_as_team_sync_turns_on_stops_until_its_home_is_confirmed() {
        let h = hosts().await;
        let bin = Path::new("/opt/moonlet");
        let mira = hire(&h.book, "Mira");
        let chat = h.book.teammate_chat(&mira.id, bin).unwrap();
        wait_until("its agent starts", || starts(&h.book, &mira.id).len() == 1).await;
        h.mini.set_team_sync(&ws(&h.mini), true).unwrap();
        h.book.apply_account(h.mini.account_changes_for(&h.book.account_version()));
        let t = h.book.list_team().remove(0);
        assert_eq!((t.home_wait, t.runs_here, t.chat), (Some(HomeWait::Central), false, None));
        assert!(!h.book.terminals.list().iter().any(|i| i.id == chat), "its chat stopped, not left running unlisted");
        h.sync();
        assert!(h.book.list_team().remove(0).runs_here);
        let again = h.book.teammate_chat(&mira.id, bin).unwrap();
        assert_ne!(again, chat);
        assert_eq!(h.book.terminals.list().iter().filter(|i| h.book.teammate_of(i.id).is_some()).count(), 1, "one chat for it");
    }

    /// X127: a teammate let go on another host ends its chat on its home,
    /// and what it had there goes, as a let-go made there does.
    #[tokio::test]
    async fn a_teammate_let_go_on_another_host_ends_its_chat_on_its_home() {
        let (h, mira, chat, _chats) = running_on_book().await;
        let token = h.book.team.token(&mira.id).unwrap();
        h.air.let_go_on_log(&mira.id).unwrap();
        h.sync();
        assert_eq!(h.book.list_team(), []);
        assert!(!h.book.terminals.list().iter().any(|i| i.id == chat), "its chat is gone");
        assert!(!h.book.team.holds_token(&mira.id, &token));
    }

    /// A session keeps its teammate's rules after the teammate is let go on
    /// another host; a host where no session names it keeps nothing of it.
    #[tokio::test]
    async fn a_teammate_let_go_on_another_host_leaves_its_rules_only_where_a_session_names_it() {
        let (h, mira, chat, _chats) = running_on_book().await;
        let repo = crate::git::tests::repo().await;
        let r = h.book.add_project(&repo.path().display().to_string()).await.unwrap();
        let req = SessionCreate { name: Some("Search".into()), agent: Some("none".into()), spawned_by: Some(chat), cols: 80, rows: 24, ..SessionCreate::new(&r.id) };
        let s = h.book.create_session(req).await.unwrap();
        let mut events = h.book.terminals.subscribe_events();
        h.air.let_go_on_log(&mira.id).unwrap();
        h.sync();
        assert_eq!(h.book.list_team(), []);
        // The app hears of it, for the session's bar.
        let mut named = Vec::new();
        while let Ok(m) = events.try_recv() {
            if let moonlet_proto::Message::Event { name, data } = m
                && name == methods::EV_SESSIONS_CHANGED
            {
                named.extend(data.as_array().into_iter().flatten().filter(|d| d["id"] == s.id.as_str()).map(|d| d["let_go_name"].clone()));
            }
        }
        assert_eq!(named.last(), Some(&serde_json::json!("Mira")));
        assert_eq!(h.book.teammate_behind(s.terminals[0]).unwrap().map(|t| t.name), Some("Mira".to_string()));
        for other in [&h.air, &h.mini] {
            assert!(other.team.kept_rules(&mira.id).unwrap().is_none(), "no session on this host names Mira");
        }
    }

    /// X127, ADR 0017: the same for its channel chats, and what they cost
    /// stays counted in the channel.
    #[tokio::test]
    async fn a_teammate_let_go_on_another_host_ends_its_channel_chats_on_its_home() {
        let (h, mira, _chat, chats) = running_on_book().await;
        let c = channel_of(&h.book, &mira).await;
        post(&h.book, &c.id, "@Mira build it");
        let in_channel = running(&h.book)[1].0;
        wait_until("her turn ends", || chats.state(in_channel).is_ok_and(|s| s.cost_usd > 0.0)).await;
        let token = h.book.team.token(&mira.id).unwrap();
        posts_as_mira(&h.book, in_channel, &token).unwrap();
        h.air.let_go_on_log(&mira.id).unwrap();
        h.sync();
        assert_eq!(titles(&h.book), Vec::<String>::new());
        assert!(!h.book.team.holds_token(&mira.id, &token));
        assert_eq!(h.book.channel_pinned(&c.id, &|_| None).unwrap().spent_today, 0.01);
    }

    /// X127: a teammate paused on another host stops the turn its chat on
    /// its home is in, and the messages that waited behind it are dropped,
    /// as a pause made there does.
    #[tokio::test]
    async fn a_pause_from_another_host_stops_the_turn_and_drops_what_waited() {
        let h = hosts().await;
        let bin = Path::new("/opt/moonlet");
        // The stand-in agent asks to run a command when told to, so the
        // chat's first turn stays open.
        let mira = h.book.hire_teammate(TeamHire { workspace: ws(&h.book), name: "Mira".into(), role: "CTO".into(), instructions: "run a command".into(), ..Default::default() }).unwrap();
        h.mini.set_team_sync(&ws(&h.mini), true).unwrap();
        h.sync();
        let chat = h.book.teammate_chat(&mira.id, bin).unwrap();
        let chats = h.book.chats.get().unwrap().clone();
        wait_until("the chat asks", || chats.state(chat).unwrap().pending.len() == 1).await;
        chats.send(chat, "and then this", &[]).unwrap();
        assert_eq!(chats.state(chat).unwrap().queued.len(), 1);

        h.air.pause_on_log(&mira.id).unwrap();
        h.sync();
        assert!(h.book.list_team()[0].paused);
        wait_until("the turn stops", || {
            let st = chats.state(chat).unwrap();
            st.pending.is_empty() && st.status != "working" && st.status != "blocked"
        })
        .await;
        wait_until("the queue empties", || chats.state(chat).unwrap().queued.is_empty()).await;
    }

    /// X127, X145: what waited in a channel for a synced teammate that was
    /// paused reaches it as the user resumes it on its home.
    #[tokio::test]
    async fn a_synced_teammate_resumed_on_its_home_is_sent_what_waited_in_its_channels() {
        let h = hosts().await;
        let bin = Path::new("/opt/moonlet");
        let repo = crate::git::tests::repo().await;
        let project = h.book.add_project(&repo.path().display().to_string()).await.unwrap().id;
        let mira = hire(&h.book, "Mira");
        h.mini.set_team_sync(&ws(&h.mini), true).unwrap();
        h.sync();
        let made = methods::ChannelCreate { workspace: ws(&h.book), name: "Board search".into(), projects: vec![project], goal: String::new(), teammates: vec![mira.id.clone()], task: None };
        let c = h.book.channel_create(made).unwrap();
        let pause = |paused: bool| h.book.update_teammate(TeamUpdate { id: mira.id.clone(), paused: Some(paused), ..Default::default() }, bin).unwrap();
        pause(true);
        h.book.channel_post(methods::ChannelPost { id: c.id, text: "@Mira check the filters".into(), kind: None, to: vec![], options: vec![], files: vec![] }, bin).unwrap();
        let chats = || h.book.terminals.list().into_iter().filter(|i| i.chat).map(|i| i.title).collect::<Vec<_>>();
        assert_eq!(chats(), Vec::<String>::new());
        pause(false);
        assert_eq!(chats(), ["Mira · #board-search"]);
    }

    /// X127: when the central host moves a teammate's home away, its chat
    /// on the old home ends, as for a let-go, and its token with it. What
    /// stays on that host stays: its write folders.
    #[tokio::test]
    async fn a_home_moved_away_ends_the_chat_there_and_keeps_what_stays_on_that_host() {
        let (h, mira, chat, _chats) = running_on_book().await;
        let notes = tempfile::tempdir().unwrap();
        let dir = notes.path().canonicalize().unwrap().display().to_string();
        h.book.team.update(TeamUpdate { id: mira.id.clone(), write_dirs: Some(vec![dir.clone()]), ..Default::default() }).unwrap();
        let token = h.book.team.token(&mira.id).unwrap();
        h.mini.move_home(&mira.id, "air", 1).unwrap();
        h.sync();
        assert!(!h.book.terminals.list().iter().any(|i| i.id == chat), "its chat is gone");
        let t = h.book.list_team().remove(0);
        assert_eq!((t.home.as_deref(), t.chat, t.write_dirs), (Some("air"), None, vec![dir]));
        assert!(!h.book.team.holds_token(&mira.id, &token));
    }

    /// The records of team sync's own kinds among `changes`.
    fn of_team_sync(changes: Vec<Change>) -> Vec<Change> {
        changes.into_iter().filter(|c| ["team_sync", "teammate", "teammate_access", "teammate_home", "routine"].contains(&c.kind.as_str())).collect()
    }

    /// Host `n` after its daemon started again, with team sync locked.
    fn again_locked(h: &Hosts, n: usize, name: &str) -> Arc<SessionManager> {
        let dir = h._homes[n].path();
        let m = SessionManager::load(dir.join("state.json"), dir.join("worktrees"), TerminalManager::new(dir.join("t.sock"), Default::default()));
        m.lock_team_sync();
        m.attach_account(dir.join("account.json"), name).unwrap();
        m.set_central_account(Some("mini".into()));
        m.sync_team();
        m
    }

    /// X127 (the lock): a member team sync is locked on goes on with its own
    /// teammates as they are, whatever the central host sets: the switch,
    /// another home, other access, a teammate of its own. It writes no
    /// record of theirs, and passes on nothing less.
    #[tokio::test]
    async fn a_host_team_sync_is_locked_on_goes_by_nothing_the_account_says_of_a_team() {
        let h = hosts().await;
        let bin = Path::new("/opt/moonlet");
        h.book.lock_team_sync();
        let mira = hire(&h.book, "Mira");
        let mut standup = routine("Stand-up", "9:00");
        standup.id = "r1".into();
        h.book.update_teammate(TeamUpdate { id: mira.id.clone(), connectors: Some(vec!["linear".into()]), routines: Some(vec![standup]), ..Default::default() }, bin).unwrap();
        let chat = h.book.teammate_chat(&mira.id, bin).unwrap();
        wait_until("its agent starts", || starts(&h.book, &mira.id).len() == 1).await;
        let (before, file) = (h.book.list_team(), std::fs::read(h._homes[1].path().join("team.json")).unwrap());

        let noa = hire(&h.mini, "Noa");
        h.mini.set_team_sync(&ws(&h.mini), true).unwrap();
        for (kind, field, value) in [
            ("teammate", "workspace", serde_json::json!(ws(&h.mini))),
            ("teammate", "name", serde_json::json!("Mira")),
            ("teammate", "role", serde_json::json!("QA")),
            ("teammate", "paused_at", serde_json::json!(now_ms())),
            ("teammate_access", "connectors", serde_json::json!([])),
            ("teammate_home", "host", serde_json::json!("air")),
            ("teammate_home", "epoch", serde_json::json!(5)),
        ] {
            written_by_itself(&h.mini, kind, &mira.id, field, value);
        }
        h.sync();
        assert_eq!(h.air.list_team().len(), 2, "a host it can be used on lists both");
        let same = |m: &SessionManager, when: &str| {
            assert_eq!(m.list_team(), before, "{when}");
            assert!(!m.team_sync_enabled(&ws(m)), "{when}");
            assert!(m.runs_here(&before[0]).is_ok(), "{when}");
            assert_eq!(std::fs::read(h._homes[1].path().join("team.json")).unwrap(), file, "{when}");
            assert_eq!(of_team_sync(m.own_changes_for(&h.air)), [], "{when}");
            assert!(of_team_sync(m.account_changes_for(&Default::default())).iter().any(|c| c.id == noa.id), "it holds the others' for whoever asks: {when}");
        };
        same(&h.book, "while it runs");
        assert!(h.book.terminals.list().iter().any(|i| i.id == chat));
        assert_eq!(starts(&h.book, &mira.id).len(), 1);

        // Deleted by the central host, it stays here all the same.
        h.mini.let_go_teammate(&mira.id).unwrap();
        h.sync();
        same(&h.book, "let go elsewhere");
        same(&again_locked(&h, 1, "book"), "after a restart");
    }

    /// X127 (the lock): on a central host team sync is locked on nobody turns
    /// it on, by its app or by a record, off changes nothing, and moving or
    /// confirming a home answers as with team sync off.
    #[tokio::test]
    async fn a_central_host_team_sync_is_locked_on_refuses_to_turn_it_on() {
        let h = hosts().await;
        let off = |h: &Hosts, id: &str| (h.mini.move_teammate_home(id, "book", 0).unwrap_err().to_string(), h.mini.confirm_teammate_home(id, 1, &Default::default()).unwrap_err().to_string());
        let noa = hire(&h.mini, "Noa");
        let unlocked = off(&h, &noa.id);
        h.mini.lock_team_sync();
        let version = h.mini.account_version();
        assert_eq!(h.mini.set_team_sync(&ws(&h.mini), true).unwrap_err().to_string(), "Team sync is not available yet");
        h.mini.set_team_sync(&ws(&h.mini), false).unwrap();
        assert_eq!(off(&h, &noa.id), unlocked);
        assert_eq!(unlocked, (format!("no teammate {}", noa.id), "Noa's team is not synced, so it runs here".to_string()));
        // Nothing of a team goes on its log, whatever asks for it.
        let kim = serde_json::json!({ "workspace": ws(&h.mini), "name": "Kim", "role": "QA" });
        assert_eq!(h.mini.hire_on_log("t-kim", kim.as_object().unwrap(), &Default::default()).unwrap_err().to_string(), "Team sync is not available yet");
        assert_eq!(h.mini.account_version(), version);

        // As it could be left in its own log, or be written into a member's.
        written_by_itself(&h.mini, "team_sync", &ws(&h.mini), "enabled", serde_json::json!(true));
        written_by_itself(&h.book, "team_sync", &ws(&h.book), "enabled", serde_json::json!(true));
        let mira = hire(&h.mini, "Mira");
        h.sync();
        assert!(!h.mini.team_sync_enabled(&ws(&h.mini)));
        h.mini.set_team_sync(&ws(&h.mini), false).unwrap();
        assert_eq!(h.mini.list_team().iter().map(|t| (&t.id, t.home.is_some(), t.runs_here)).collect::<Vec<_>>(), [(&noa.id, false, true), (&mira.id, false, true)]);
        assert_eq!(of_team_sync(h.mini.own_changes_for(&h.book)), []);
        assert!(of_team_sync(h.mini.account_changes_for(&Default::default())).iter().all(|c| c.kind == "team_sync"));
    }

    /// X127 (the lock): where no host can use team sync, a change of the
    /// central host, a restart and a link again leave every team as it was,
    /// and the account says nothing of it.
    #[tokio::test]
    async fn a_change_of_central_host_asks_nothing_where_team_sync_is_locked() {
        let h = hosts().await;
        for (m, name) in h.all().into_iter().zip(["Noa", "Mira", "Edgar"]) {
            m.lock_team_sync();
            hire(m, name);
        }
        h.sync();
        let teams: Vec<Vec<Teammate>> = h.all().iter().map(|m| m.list_team()).collect();
        takes_over(&h.air, "mini");
        h.mini.set_central_here(false);
        for m in [&h.mini, &h.book] {
            m.exchange_with(&h.air, Some("air"));
            m.exchange_with(&h.air, None);
            m.sync_team();
        }
        let after: Vec<Vec<Teammate>> = h.all().iter().map(|m| m.list_team()).collect();
        assert_eq!(after, teams);
        assert!(after.iter().flatten().all(|t| t.home_wait.is_none() && t.runs_here));
        assert_eq!(again_locked(&h, 1, "book").list_team(), teams[1]);
        let said = h.air.account_changes_for(&Default::default());
        assert_eq!(of_team_sync(said.clone()), []);
        let fields: BTreeSet<&str> = said.iter().filter(|c| c.kind == "referee" || c.kind == "worker").filter_map(|c| match &c.op { moonlet_proto::types::ChangeOp::Set { field, .. } => Some(field.as_str()), _ => None }).collect();
        assert_eq!(fields.into_iter().filter(|f| ["replaced_by", "alone", "heard"].contains(f)).collect::<Vec<_>>(), Vec::<&str>::new());
    }

    /// X127 (the lock): a team that was synced before is each home's own from
    /// the start that finds team sync locked, as when it is turned off, also
    /// when that cannot be saved at once: nobody is lost, what runs goes on,
    /// and what waited for a word still does. The log is not read again.
    #[tokio::test]
    async fn a_team_synced_before_is_each_homes_own_where_team_sync_is_locked() {
        let (h, mira, chat, _chats) = running_on_book().await;
        let noa = hire(&h.mini, "Noa");
        let edgar = hire(&h.mini, "Edgar");
        h.sync();
        h.mini.move_home(&edgar.id, "air", 1).unwrap();
        h.sync();
        let blocked = not_saved(&h, 1);
        for m in h.all() {
            m.lock_team_sync();
            m.sync_team();
        }
        assert_eq!(h.book.list_team().len(), 3, "not taken while it cannot be saved");
        drop(blocked);
        h.book.save_team_again();

        let own = |m: &SessionManager| m.list_team().into_iter().map(|t| (t.id, t.home_wait, t.runs_here)).collect::<Vec<_>>();
        let kept = || {
            assert_eq!(own(&h.mini), [(noa.id.clone(), None, true)]);
            assert_eq!(own(&h.book), [(mira.id.clone(), None, true)]);
            assert_eq!(own(&h.air), [(edgar.id.clone(), Some(HomeWait::Confirm), false)]);
        };
        kept();
        assert_eq!(h.book.list_team()[0].connectors, ["linear"]);
        assert!(h.book.terminals.list().iter().any(|i| i.id == chat));
        assert_eq!(starts(&h.book, &mira.id).len(), 1);

        for (n, name) in [(1, "book"), (2, "air")] {
            assert_eq!(own(&again_locked(&h, n, name)), own([&h.mini, &h.book, &h.air][n]));
        }
        written_by_itself(&h.mini, "teammate_home", &mira.id, "host", serde_json::json!("air"));
        written_by_itself(&h.mini, "teammate_home", &mira.id, "epoch", serde_json::json!(5));
        h.sync();
        kept();
        // The user's word on the Mac it waits on.
        confirm(&h.air, &edgar.id, 2).unwrap();
        assert_eq!(own(&h.air), [(edgar.id.clone(), None, true)]);
    }

    /// #board-search on `m`, with the first project it has and Mira in it.
    async fn channel_of(m: &Arc<SessionManager>, mira: &Teammate) -> moonlet_proto::types::Channel {
        let repo = crate::git::tests::repo().await;
        let project = m.add_project(&repo.path().display().to_string()).await.unwrap().id;
        let made = methods::ChannelCreate { workspace: ws(m), name: "Board search".into(), projects: vec![project], goal: String::new(), teammates: vec![mira.id.clone()], task: None };
        m.channel_create(made).unwrap()
    }

    fn post(m: &SessionManager, channel: &str, text: &str) {
        let said = methods::ChannelPost { id: channel.into(), text: text.into(), kind: None, to: vec![], options: vec![], files: vec![] };
        m.channel_post(said, Path::new("/opt/moonlet")).unwrap();
    }

    /// The chats that run on `m`, each with its title.
    fn running(m: &SessionManager) -> Vec<(TerminalId, String)> {
        let mut all: Vec<(TerminalId, String)> = m.terminals.list().into_iter().filter(|i| i.chat).map(|i| (i.id, i.title)).collect();
        all.sort();
        all
    }

    fn titles(m: &SessionManager) -> Vec<String> {
        running(m).into_iter().map(|(_, title)| title).collect()
    }

    /// What the chat of Mira in #board-search, `chat`, is told when it posts
    /// there with `token`.
    fn posts_as_mira(m: &SessionManager, chat: TerminalId, token: &str) -> Result<moonlet_proto::types::Post> {
        let said = methods::ChannelTeammatePost { terminal: chat, token: token.into(), channel: "board-search".into(), text: "Built.".into(), kind: None, to: vec![], options: vec![], files: vec![] };
        m.channel_teammate_post(chat, token, said, Path::new("/opt/moonlet"))
    }

    /// X127, ADR 0017: a home moved away ends the teammate's channel chats
    /// on the old home too, with what they cost counted, and leaves it in
    /// its channels. Moved back and confirmed, it has a new token.
    #[tokio::test]
    async fn a_home_moved_away_ends_the_channel_chats_there() {
        let (h, mira, _chat, chats) = running_on_book().await;
        let c = channel_of(&h.book, &mira).await;
        post(&h.book, &c.id, "@Mira build it");
        assert_eq!(titles(&h.book), ["Mira", "Mira · #board-search"]);
        let in_channel = running(&h.book)[1].0;
        wait_until("her turn ends", || chats.state(in_channel).is_ok_and(|s| s.cost_usd > 0.0)).await;
        let token = h.book.team.token(&mira.id).unwrap();
        posts_as_mira(&h.book, in_channel, &token).unwrap();

        h.mini.move_home(&mira.id, "air", 1).unwrap();
        h.sync();
        assert_eq!(titles(&h.book), Vec::<String>::new());
        assert_eq!(posts_as_mira(&h.book, in_channel, &token).unwrap_err().to_string(), "only a teammate's chat does this");
        assert_eq!(h.book.channel(&c.id).unwrap().teammates, [mira.id.clone()]);
        assert_eq!(h.book.channel_pinned(&c.id, &|_| None).unwrap().spent_today, 0.01);

        h.mini.move_home(&mira.id, "book", 2).unwrap();
        h.sync();
        confirm(&h.book, &mira.id, 3).unwrap();
        post(&h.book, &c.id, "@Mira go on");
        assert_eq!(titles(&h.book), ["Mira · #board-search"]);
        assert!(posts_as_mira(&h.book, running(&h.book)[0].0, &token).is_err(), "the old token is good again");
    }

    /// X127: a move that is refused, or that no host hears of, changes
    /// nothing: the chats run on.
    #[tokio::test]
    async fn a_home_that_is_not_moved_leaves_the_channel_chats_running() {
        let (h, mira, _chat, _chats) = running_on_book().await;
        let c = channel_of(&h.book, &mira).await;
        post(&h.book, &c.id, "@Mira build it");
        let before = running(&h.book);
        h.mini.move_home(&mira.id, "air", 7).unwrap_err();
        h.air.move_home(&mira.id, "air", 1).unwrap_err();
        h.sync();
        assert_eq!(running(&h.book), before);
        assert_eq!(before.len(), 2);
    }

    /// X127, ADR 0017: as team sync turns on, a teammate with a channel
    /// chat and no other stops there until its home is confirmed. Turned
    /// off, its home keeps the channel chat.
    #[tokio::test]
    async fn a_channel_chat_stops_as_team_sync_turns_on_until_its_home_is_confirmed_and_outlives_its_end() {
        let h = hosts().await;
        let mira = hire(&h.book, "Mira");
        let c = channel_of(&h.book, &mira).await;
        post(&h.book, &c.id, "@Mira build it");
        assert_eq!(titles(&h.book), ["Mira · #board-search"]);
        h.mini.set_team_sync(&ws(&h.mini), true).unwrap();
        h.book.apply_account(h.mini.account_changes_for(&h.book.account_version()));
        assert_eq!(titles(&h.book), Vec::<String>::new());

        h.sync();
        assert!(h.book.list_team().remove(0).runs_here);
        post(&h.book, &c.id, "@Mira go on");
        let confirmed = running(&h.book);
        assert_eq!(titles(&h.book), ["Mira · #board-search"]);
        h.mini.set_team_sync(&ws(&h.mini), false).unwrap();
        h.sync();
        assert_eq!(h.book.list_team().remove(0).home, None);
        assert_eq!(running(&h.book), confirmed);
        post(&h.book, &c.id, "@Mira and again");
        assert_eq!(running(&h.book), confirmed);
    }

    /// X127: what this host could not save of the log's team it takes again
    /// at the next change, and a daemon started since lists it.
    #[tokio::test]
    async fn a_team_from_the_log_that_cannot_be_saved_is_taken_again_at_the_next_change() {
        let (h, mira, _chat, _chats) = running_on_book().await;
        let team = h._homes[1].path().join("team.json");
        std::fs::rename(&team, team.with_extension("aside")).unwrap();
        std::fs::create_dir_all(team.join("in-the-way")).unwrap();
        h.mini.move_home(&mira.id, "air", 1).unwrap();
        h.sync();
        assert_eq!(titles(&h.book), Vec::<String>::new());
        std::fs::remove_dir_all(&team).unwrap();
        std::fs::rename(team.with_extension("aside"), &team).unwrap();

        h.mini.update_teammate_on_log(&mira.id, serde_json::json!({ "role": "QA lead" }).as_object().unwrap()).unwrap();
        h.sync();
        let again = SessionManager::load(h._homes[1].path().join("state.json"), h._homes[1].path().join("worktrees"), TerminalManager::new(h._homes[1].path().join("t.sock"), Default::default()));
        let t = again.list_team().remove(0);
        assert_eq!((t.role.as_str(), t.home.as_deref(), t.runs_here, t.chat), ("QA lead", Some("air"), false, None));
    }

    /// X127: a home's move this host could not save: the teammate does not
    /// start here again meanwhile, by its page or by a post, and the next
    /// look, with no change on the account, takes the move.
    #[tokio::test]
    async fn a_teammate_whose_move_cannot_be_saved_does_not_start_here_and_the_next_look_saves_it() {
        let (h, mira, _chat, _chats) = running_on_book().await;
        let c = channel_of(&h.book, &mira).await;
        let team = h._homes[1].path().join("team.json");
        std::fs::rename(&team, team.with_extension("aside")).unwrap();
        std::fs::create_dir_all(team.join("in-the-way")).unwrap();
        h.mini.move_home(&mira.id, "air", 1).unwrap();
        h.sync();
        std::fs::remove_dir_all(&team).unwrap();
        std::fs::rename(team.with_extension("aside"), &team).unwrap();

        let started = h.book.teammate_chat(&mira.id, Path::new("/opt/moonlet"));
        assert_eq!(started.unwrap_err().to_string(), "Mira does not run on this Mac any more");
        post(&h.book, &c.id, "@Mira build it");
        assert_eq!(titles(&h.book), Vec::<String>::new());

        h.book.save_team_again();
        let t = h.book.list_team().remove(0);
        assert_eq!((t.home.as_deref(), t.runs_here), (Some("air"), false));
        assert_eq!(h.book.teammate_chat(&mira.id, Path::new("/opt/moonlet")).unwrap_err().to_string(), "Mira runs on Air");
    }

    /// X127: a move of which a host has only the first part, the host and
    /// not its number, starts the teammate nowhere: it waits as one without
    /// a home. With the rest, it waits for the user there.
    #[tokio::test]
    async fn a_move_of_which_only_a_part_arrived_starts_the_teammate_nowhere() {
        let (h, mira, _chat, _chats) = running_on_book().await;
        h.mini.move_home(&mira.id, "air", 1).unwrap();
        let mut first = h.mini.account_changes_for(&h.air.account_version());
        let cut = first.iter().rposition(|c| c.kind == "teammate_home" && matches!(&c.op, moonlet_proto::types::ChangeOp::Set { field, .. } if field == "host")).unwrap();
        let rest = first.split_off(cut + 1);
        let starts = |m: &SessionManager| m.teammate_chat(&mira.id, Path::new("/opt/moonlet")).unwrap_err().to_string();
        for m in [&h.air, &h.book] {
            m.apply_account(first.clone());
            assert_eq!(starts(m), "Mira waits: choose where it runs. Last on MacBook.");
        }
        for m in [&h.air, &h.book] {
            m.apply_account(rest.clone());
        }
        assert_eq!(starts(&h.air), "Mira waits for your confirmation on this Mac");
        assert_eq!(starts(&h.book), "Mira runs on Air");
    }

    /// X127 (decisions 5 and 7): a home the central host moved to a host
    /// waits there for the user's confirmation on that Mac: its chat, its
    /// routines and its night wait, and it says so. The folders it may
    /// write to start empty there, even on a host that had some for it
    /// when it was its home before. The confirmation is of that home's
    /// number and stays on that Mac: nothing goes on the log. A stale
    /// number, or a host that is not its home, is refused.
    #[tokio::test]
    async fn a_moved_home_waits_for_the_users_confirmation_on_that_mac_with_no_write_folders() {
        let h = hosts().await;
        let bin = Path::new("/opt/moonlet");
        h.mini.set_team_sync(&ws(&h.mini), true).unwrap();
        h.sync();
        let mira = hire(&h.book, "Mira");
        h.sync();
        let notes = tempfile::tempdir().unwrap();
        let dir = notes.path().canonicalize().unwrap().display().to_string();
        h.book.update_teammate(TeamUpdate { id: mira.id.clone(), write_dirs: Some(vec![dir.clone()]), routines: Some(vec![routine("Stand-up", "9:00")]), ..Default::default() }, bin).unwrap();
        h.sync();
        let nine = (now_ms() / 86_400_000 + 3) * 86_400_000 + 9 * 3_600_000;

        h.mini.move_home(&mira.id, "air", 1).unwrap();
        h.sync();
        h.air.set_cli(bin);
        let t = h.air.list_team().remove(0);
        assert_eq!((t.home.as_deref(), t.home_epoch, t.home_wait, t.runs_here, t.write_dirs.len()), (Some("air"), 2, Some(HomeWait::Confirm), false, 0));
        assert_eq!(h.air.teammate_chat(&mira.id, bin).unwrap_err().to_string(), "Mira waits for your confirmation on this Mac");
        assert_eq!(h.air.run_due_routines(nine, 0), 0);
        let logged = h.air.own_log().unwrap().1;
        let t = confirm(&h.air, &mira.id, 2).unwrap();
        assert_eq!((t.home_wait, t.runs_here), (None, true));
        assert_eq!(h.air.own_log().unwrap().1, logged, "the confirmation is this Mac's alone");
        assert_eq!(h.air.run_due_routines(nine, 0), 1);

        h.mini.move_home(&mira.id, "book", 2).unwrap();
        h.sync();
        h.book.set_cli(bin);
        let t = h.book.list_team().remove(0);
        assert_eq!((t.home_epoch, t.home_wait, t.runs_here, t.write_dirs.len()), (3, Some(HomeWait::Confirm), false, 0), "its old write folders are not given back");
        let stale = confirm(&h.book, &mira.id, 2).unwrap_err();
        assert!(stale.is::<crate::team::StaleHome>(), "{stale}");
        assert_eq!(confirm(&h.air, &mira.id, 3).unwrap_err().to_string(), "Mira runs on MacBook");
        let t = confirm(&h.book, &mira.id, 3).unwrap();
        assert_eq!((t.home_wait, t.runs_here, t.write_dirs.len()), (None, true, 0));
        assert!(h.book.teammate_chat(&mira.id, bin).is_ok());
    }

    /// X127 (6b): another host lists a teammate whose home the central
    /// host does not reach as away, since when and whether it said it is
    /// going to sleep, from what the central host pushes; a message to it
    /// there is refused with that wording. Its home is not affected, nor is
    /// a teammate whose home is not away, and it is back once its home is.
    #[tokio::test]
    async fn a_teammate_whose_home_is_away_says_since_when_and_a_message_to_it_is_refused() {
        use moonlet_proto::types::Away;
        let h = hosts().await;
        let bin = Path::new("/opt/moonlet");
        h.mini.set_team_sync(&ws(&h.mini), true).unwrap();
        h.sync();
        let mira = hire(&h.book, "Mira");
        let ivy = hire(&h.mini, "Ivy");
        h.sync();
        // 14:02 on this host's clock, on 18 December 2025.
        let day = 20_440 * 86_400_000u64;
        let since = (day as i64 + (14 * 3_600 + 2 * 60) * 1_000 - crate::team::local_offset_s(day) * 1_000) as u64;
        let away = |asleep| BTreeMap::from([("book".to_string(), Away { since, asleep })]);
        let listed = |m: &SessionManager, id: &str| m.list_team().into_iter().find(|t| t.id == id).unwrap();

        h.air.set_members_away(away(false));
        let t = listed(&h.air, &mira.id);
        assert_eq!((t.home_wait, t.runs_here), (Some(HomeWait::Away { since, asleep: false }), false));
        assert_eq!(h.air.teammate_chat(&mira.id, bin).unwrap_err().to_string(), "Mira runs on MacBook, offline since 14:02");
        assert_eq!(listed(&h.air, &ivy.id).home_wait, None, "its home is not away");
        h.air.set_members_away(away(true));
        assert_eq!(h.air.teammate_chat(&mira.id, bin).unwrap_err().to_string(), "Mira runs on MacBook, asleep since 14:02");

        h.book.set_members_away(away(false));
        let t = listed(&h.book, &mira.id);
        assert_eq!((t.home_wait, t.runs_here), (None, true), "its home runs it");

        h.air.set_members_away(BTreeMap::new());
        let t = listed(&h.air, &mira.id);
        assert_eq!((t.home_wait, t.runs_here), (None, false));
        assert_eq!(h.air.teammate_chat(&mira.id, bin).unwrap_err().to_string(), "Mira runs on MacBook");
    }

    /// X127, X141: an ask card for a change to a teammate whose home is
    /// another Mac names that home, where what only its home or the
    /// central host may change is allowed; one for a teammate that runs
    /// here, or a hire, names none.
    #[tokio::test]
    async fn an_ask_card_names_the_home_of_a_teammate_that_runs_on_another_mac() {
        let h = hosts().await;
        let bin = Path::new("/opt/moonlet");
        h.book.set_cli(bin);
        let mira = hire(&h.mini, "Mira");
        let noa = hire(&h.book, "Noa");
        h.mini.set_team_sync(&ws(&h.mini), true).unwrap();
        h.sync();
        h.book.update_teammate(TeamUpdate { id: noa.id.clone(), edits_team: Some(true), ..Default::default() }, bin).unwrap();
        let chat = h.book.teammate_chat(&noa.id, bin).unwrap();
        let token = h.book.team.token(&noa.id).unwrap();
        let wider = |name: &str| methods::TeamSet { terminal: chat, token: token.clone(), teammate: name.into(), changes: TeamUpdate { connectors: Some(vec!["linear".into()]), ..Default::default() } };
        let there = h.book.team_set(chat, wider("Mira"), bin).unwrap().ask.unwrap();
        assert_eq!((there.teammate.as_str(), there.home_name.as_deref()), (mira.id.as_str(), Some("Studio mini")));
        let here = h.book.team_set(chat, wider("Noa"), bin).unwrap().ask.unwrap();
        assert_eq!(here.home_name, None);
    }

    /// X127, X141: an agent's change of one routine that waited for the user
    /// is made on the routines as they are when it is allowed: one added
    /// meanwhile on another host stays. The card shows the whole list.
    #[tokio::test]
    async fn an_agents_change_of_one_routine_keeps_those_added_while_it_waited() {
        let h = hosts().await;
        let bin = Path::new("/opt/moonlet");
        h.book.set_cli(bin);
        h.mini.set_team_sync(&ws(&h.mini), true).unwrap();
        h.sync();
        let noa = hire(&h.book, "Noa");
        h.sync();
        h.book.update_teammate(TeamUpdate { id: noa.id.clone(), edits_team: Some(true), routine: Some(routine("Standup", "9:00")), ..Default::default() }, bin).unwrap();
        h.sync();
        let chat = h.book.teammate_chat(&noa.id, bin).unwrap();
        let token = h.book.team.token(&noa.id).unwrap();
        let asks = |changes: TeamUpdate| h.book.team_set(chat, methods::TeamSet { terminal: chat, token: token.clone(), teammate: "Noa".into(), changes }, bin).unwrap().ask.unwrap();
        let retro = asks(TeamUpdate { routine: Some(routine("Retro", "16:00")), ..Default::default() });
        assert_eq!(retro.lines[0], "Routines: Standup → Standup, Retro");
        let standup = h.book.list_team()[0].routines[0].id.clone();
        let gone = asks(TeamUpdate { delete_routine: Some(standup), ..Default::default() });
        assert_eq!(gone.lines, ["Routines: Standup → none"]);

        h.air.update_teammate(TeamUpdate { id: noa.id.clone(), routine: Some(routine("Triage", "10:00")), ..Default::default() }, bin).unwrap();
        h.sync();
        for id in [retro.id, gone.id] {
            h.book.answer_settings_ask(&id, true, bin).unwrap();
        }
        h.sync();
        for m in h.all() {
            let names: BTreeSet<String> = m.list_team().remove(0).routines.into_iter().map(|r| r.name).collect();
            assert_eq!(names, BTreeSet::from(["Retro".to_string(), "Triage".to_string()]));
        }
    }

    /// X127, X148: a change of one routine an agent asked for before team
    /// sync was turned on is made once the user allows it with team sync on.
    /// One whose routine was changed on another host meanwhile is refused.
    #[tokio::test]
    async fn an_agents_change_of_a_routine_waits_over_team_sync_turned_on_and_is_refused_once_it_changed_elsewhere() {
        use moonlet_proto::types::RoutineWhen;
        let h = hosts().await;
        let bin = Path::new("/opt/moonlet");
        h.book.set_cli(bin);
        let noa = hire(&h.book, "Noa");
        h.book.update_teammate(TeamUpdate { id: noa.id.clone(), edits_team: Some(true), routine: Some(routine("Standup", "9:00")), ..Default::default() }, bin).unwrap();
        let asks_for = |at: &str| {
            let (chat, token) = (h.book.teammate_chat(&noa.id, bin).unwrap(), h.book.team.token(&noa.id).unwrap());
            let id = h.book.list_team()[0].routines[0].id.clone();
            let later = moonlet_proto::types::Routine { id, ..routine("Standup", at) };
            let changes = TeamUpdate { routine: Some(later), ..Default::default() };
            h.book.team_set(chat, methods::TeamSet { terminal: chat, token, teammate: "Noa".into(), changes }, bin).unwrap().ask.unwrap()
        };
        let ask = asks_for("10:00");
        h.mini.set_team_sync(&ws(&h.mini), true).unwrap();
        h.sync();
        h.book.answer_settings_ask(&ask.id, true, bin).unwrap();
        h.sync();
        for m in h.all() {
            assert_eq!(m.list_team()[0].routines[0].when, RoutineWhen::Schedule { at: "10:00".into() });
        }

        let ask = asks_for("11:00");
        let changed = moonlet_proto::types::Routine { id: h.air.list_team()[0].routines[0].id.clone(), ..routine("Standup", "8:00") };
        h.air.update_teammate(TeamUpdate { id: noa.id.clone(), routine: Some(changed), ..Default::default() }, bin).unwrap();
        h.sync();
        let refused = h.book.answer_settings_ask(&ask.id, true, bin).unwrap_err().to_string();
        assert_eq!(refused, "Standup changed after this was asked: deny it, and have it asked again");
        assert_eq!(h.book.settings_asks().len(), 1, "it waits on, to be denied");
        for m in h.all() {
            assert_eq!(m.list_team()[0].routines[0].when, RoutineWhen::Schedule { at: "8:00".into() });
        }
    }

    /// X127: a connector taken away on the central host ends the running
    /// agent on the home at once, so it does nothing more with it, and the
    /// next message starts it without; one given starts it again with it
    /// at the next message, the running one left to finish.
    #[tokio::test]
    async fn access_narrowed_elsewhere_ends_the_agent_now_and_widened_waits_for_the_next_message() {
        let (h, mira, chat, chats) = running_on_book().await;
        assert!(starts(&h.book, &mira.id)[0].contains("mcp__linear__*"));
        let connectors = |names: &[&str]| serde_json::json!({ "connectors": names }).as_object().unwrap().clone();

        h.mini.update_teammate_on_log(&mira.id, &connectors(&[])).unwrap();
        h.sync();
        assert_eq!(chats.agent_pid(chat), None, "ended now");
        chats.send(chat, "hi", &[]).unwrap();
        wait_until("it starts again", || starts(&h.book, &mira.id).len() == 2).await;
        assert!(!starts(&h.book, &mira.id)[1].contains("mcp__linear__*"));

        h.mini.update_teammate_on_log(&mira.id, &connectors(&["github"])).unwrap();
        h.sync();
        assert!(chats.agent_pid(chat).is_some(), "left running");
        assert_eq!(starts(&h.book, &mira.id).len(), 2);
        chats.send(chat, "hi again", &[]).unwrap();
        wait_until("it starts again", || starts(&h.book, &mira.id).len() == 3).await;
        assert!(starts(&h.book, &mira.id)[2].contains("mcp__github__*"));
    }

    /// X127: a connector taken away together with team sync turned off
    /// counts on the home as with it on: its agent ends now, and the next
    /// message starts it without.
    #[tokio::test]
    async fn access_narrowed_as_team_sync_turned_off_ends_the_agent_now() {
        let (h, mira, chat, chats) = running_on_book().await;
        let none = serde_json::json!({ "connectors": [] });
        h.mini.update_teammate_on_log(&mira.id, none.as_object().unwrap()).unwrap();
        h.mini.set_team_sync(&ws(&h.mini), false).unwrap();
        h.sync();
        assert_eq!(chats.agent_pid(chat), None, "ended now");
        let t = h.book.list_team().remove(0);
        assert_eq!((t.home, t.runs_here, t.chat), (None, true, Some(chat)));
        chats.send(chat, "hi", &[]).unwrap();
        wait_until("it starts again", || starts(&h.book, &mira.id).len() == 2).await;
        assert!(!starts(&h.book, &mira.id)[1].contains("mcp__linear__*"));
    }

    /// Mira running on the MacBook, with `wide` access there, that Mac away
    /// from before team sync went off until `on` was done with it on and it
    /// was off again; `meanwhile` is what the user did on the MacBook.
    async fn away_while_on(wide: TeamUpdate, meanwhile: impl Fn(&Hosts, &str), on: impl Fn(&Hosts, &str)) -> (Hosts, Teammate, TerminalId, Arc<crate::chat::runtime::ChatManager>) {
        let (h, mira, chat, chats) = running_on_book().await;
        h.book.update_teammate(TeamUpdate { id: mira.id.clone(), ..wide }, Path::new("/opt/moonlet")).unwrap();
        h.sync();
        switch(&h, false);
        h.sync();
        meanwhile(&h, &mira.id);
        chats.send(chat, "hi", &[]).unwrap();
        wait_until("it answers", || chats.agent_pid(chat).is_some() && chats.state(chat).unwrap().status == "done").await;
        switch(&h, true);
        on(&h, &mira.id);
        switch(&h, false);
        (h, mira, chat, chats)
    }

    fn on_log(h: &Hosts, id: &str, access: serde_json::Value) {
        h.mini.update_on_log(id, &fields(access), None, None).unwrap();
    }

    /// X127: a home that was away for the whole time team sync was on takes
    /// what was narrowed in it as it hears of it, though it is off: the
    /// running agent ends now and starts again by that. What was widened
    /// waits until it is on again.
    #[tokio::test]
    async fn what_was_narrowed_while_a_home_was_away_counts_there_with_team_sync_off() {
        let wide = TeamUpdate { chat_mode: Some("acceptEdits".into()), mode: Some("acceptEdits".into()), connectors: Some(vec!["linear".into(), "notion".into()]), edits_team: Some(true), board_changes: Some(false), max_sessions: Some(0), spend_per_day: Some(5.0), ..Default::default() };
        let (h, _mira, chat, chats) = away_while_on(wide, |_, _| (), |h, id| {
            on_log(h, id, serde_json::json!({ "chat_mode": "manual", "mode": "auto", "connectors": ["notion", "slack"], "edits_team": false, "board_changes": true, "max_sessions": 2, "spend_per_day": 0 }));
        }).await;
        h.sync();
        assert_eq!(chats.agent_pid(chat), None, "ended now");
        let access = |t: Teammate| (t.chat_mode.unwrap(), t.mode.unwrap(), t.connectors.join(" "), (t.edits_team, t.board_changes), (t.max_sessions, t.spend_per_day));
        let t = h.book.list_team().remove(0);
        assert_eq!((t.home.clone(), t.runs_here, t.chat), (None, true, Some(chat)));
        assert_eq!(access(t), ("manual".into(), "acceptEdits".into(), "notion".into(), (false, false), (Some(2), Some(5.0))));
        switch(&h, true);
        h.sync();
        for m in h.all() {
            assert_eq!(access(m.list_team().remove(0)), ("manual".into(), "auto".into(), "notion slack".into(), (false, true), (Some(2), None)));
        }
    }

    /// X127: the same of its projects: from every project to one, and from
    /// two to one of them.
    #[tokio::test]
    async fn projects_taken_while_a_home_was_away_are_taken_there_with_team_sync_off() {
        let h = hosts().await;
        let (shop, site) = (crate::git::tests::repo().await, crate::git::tests::repo().await);
        std::fs::write(site.path().join("site"), "x").unwrap();
        assert!(std::process::Command::new("git").args(["-c", "user.name=T", "-c", "user.email=t@example.com", "commit", "-q", "--amend", "--allow-empty", "-m", "site"]).current_dir(site.path()).status().unwrap().success());
        let mut ids = Vec::new();
        for m in [&h.mini, &h.book] {
            for repo in [&shop, &site] {
                ids.push(m.add_project(&repo.path().display().to_string()).await.unwrap().id);
            }
        }
        let bin = Path::new("/opt/moonlet");
        let (all, two) = (hire(&h.book, "Mira"), hire(&h.book, "Noa"));
        h.book.update_teammate(TeamUpdate { id: two.id.clone(), all_projects: Some(false), project_ids: Some(ids[2..].to_vec()), ..Default::default() }, bin).unwrap();
        for on in [true, false] {
            switch(&h, on);
            h.sync();
        }
        switch(&h, true);
        for t in [&all, &two] {
            h.mini.update_teammate(TeamUpdate { id: t.id.clone(), all_projects: Some(false), project_ids: Some(vec![ids[0].clone()]), ..Default::default() }, bin).unwrap();
        }
        switch(&h, false);
        h.sync();
        for t in h.book.list_team() {
            assert_eq!((t.all_projects, t.project_ids), (false, vec![ids[2].clone()]), "{}", t.name);
        }
    }

    /// X127: what was widened on the home meanwhile does not hold against
    /// what was narrowed; what is widened there afterwards does, over the
    /// next look and a restart, and counts once team sync is on again.
    #[tokio::test]
    async fn what_was_narrowed_while_a_home_was_away_is_taken_once() {
        let bin = Path::new("/opt/moonlet");
        let connectors = |id: &str, names: &[&str]| TeamUpdate { id: id.into(), connectors: Some(names.iter().map(|n| n.to_string()).collect()), ..Default::default() };
        let (mut h, mira, _chat, _chats) = away_while_on(
            connectors("", &["linear", "notion"]),
            |h, id| drop(h.book.update_teammate(connectors(id, &["linear", "notion", "slack"]), bin).unwrap()),
            |h, id| on_log(h, id, serde_json::json!({ "connectors": ["notion"] })),
        )
        .await;
        h.sync();
        assert_eq!(h.book.list_team()[0].connectors, ["notion"]);
        h.book.update_teammate(connectors(&mira.id, &["notion", "figma"]), bin).unwrap();
        h.book.sync_team();
        assert_eq!(h.book.list_team()[0].connectors, ["notion", "figma"]);
        h.book = again(&h, 1, "book");
        assert_eq!(h.book.list_team()[0].connectors, ["notion", "figma"]);
        switch(&h, true);
        h.sync();
        for m in h.all() {
            assert_eq!(m.list_team()[0].connectors, ["notion", "figma"]);
        }
    }

    /// X127: a pause made while the home was away stops the teammate there,
    /// and a routine deleted meanwhile is gone, but not one changed on the
    /// home since. A resume waits until team sync is on again, as texts do.
    #[tokio::test]
    async fn a_pause_and_a_deleted_routine_count_on_a_home_that_was_away_and_a_resume_waits() {
        let bin = Path::new("/opt/moonlet");
        let change = |id: &str| TeamUpdate { id: id.into(), ..Default::default() };
        for pauses in [true, false] {
            let (h, mira, _chat, _chats) = running_on_book().await;
            for name in ["Stand-up", "Retro"] {
                h.book.update_teammate(TeamUpdate { routine: Some(routine(name, "9:00")), ..change(&mira.id) }, bin).unwrap();
            }
            if !pauses {
                h.book.update_teammate(TeamUpdate { paused: Some(true), ..change(&mira.id) }, bin).unwrap();
            }
            h.sync();
            switch(&h, false);
            h.sync();
            let routines = h.book.list_team().remove(0).routines;
            let retro = moonlet_proto::types::Routine { text: "Ask Ana.".into(), ..routines[1].clone() };
            h.book.update_teammate(TeamUpdate { routine: Some(retro), ..change(&mira.id) }, bin).unwrap();
            switch(&h, true);
            for r in &routines {
                h.mini.update_teammate(TeamUpdate { delete_routine: Some(r.id.clone()), ..change(&mira.id) }, bin).unwrap();
            }
            h.mini.update_teammate(TeamUpdate { paused: Some(pauses), instructions: Some("Review every PR.".into()), ..change(&mira.id) }, bin).unwrap();
            switch(&h, false);
            h.sync();
            let t = h.book.list_team().remove(0);
            assert_eq!((t.paused, t.instructions.as_str(), t.routines.into_iter().map(|r| r.text).collect::<Vec<_>>()), (true, "", vec!["Ask Ana.".to_string()]), "a pause: {pauses}");
            switch(&h, true);
            h.sync();
            for m in h.all() {
                let t = m.list_team().remove(0);
                assert_eq!((t.paused, t.instructions.as_str()), (pauses, "Review every PR."), "a pause: {pauses}");
            }
        }
    }

    /// X127: while what was narrowed cannot be saved, the teammate does not
    /// run there; once it can be, it is taken by itself.
    #[tokio::test]
    async fn what_was_narrowed_while_a_home_was_away_and_cannot_be_saved_stops_it_until_it_is() {
        let (h, mira, _chat, _chats) = away_while_on(TeamUpdate::default(), |_, _| (), |h, id| on_log(h, id, serde_json::json!({ "connectors": [] }))).await;
        let blocked = not_saved(&h, 1);
        h.sync();
        assert_eq!((runs(&h, &mira.id), titles(&h.book)), (vec![], vec![]));
        assert_eq!(h.book.teammate_chat(&mira.id, Path::new("/opt/moonlet")).unwrap_err().to_string(), "Mira does not run on this Mac any more");
        drop(blocked);
        h.book.save_team_again();
        assert_eq!((runs(&h, &mira.id), h.book.list_team().remove(0).connectors), (vec!["book"], vec![]));
    }

    /// X127: the same where a central host before gave the home, and the new
    /// one counts none: it counts while the teammate waits, and after.
    #[tokio::test]
    #[ignore = "team sync is not ready yet"]
    async fn what_was_narrowed_while_a_home_was_away_counts_where_a_central_host_before_put_it() {
        let (h, mira, _chat, _chats) = running_on_book().await;
        h.mini.move_home(&mira.id, "air", 1).unwrap();
        h.sync();
        confirm(&h.air, &mira.id, 2).unwrap();
        let (_home, studio) = new_central(&h).await;
        studio.set_team_sync(&ws(&h.book), true).unwrap();
        studio.update_on_log(&mira.id, &fields(serde_json::json!({ "connectors": [] })), Some(true), None).unwrap();
        studio.set_team_sync(&ws(&h.book), false).unwrap();
        sync_with(&studio, &h);
        let t = h.air.list_team().remove(0);
        assert_eq!((listed(&h.air, &mira.id), t.connectors, t.paused), (waits(false), vec![], true));
        studio.move_teammate_home(&mira.id, "air", 0).unwrap();
        sync_with(&studio, &h);
        let t = confirm(&h.air, &mira.id, 3).unwrap();
        assert_eq!((runs(&h, &mira.id), t.connectors, t.paused), (vec!["air"], vec![], true));
    }

    /// X127: a pause together with team sync turned off stops the turn on
    /// the home, and drops what waited.
    #[tokio::test]
    async fn a_pause_as_team_sync_turned_off_stops_the_turn() {
        let (h, mira, chat, chats) = in_a_channel_on_book("run a command").await;
        wait_until("the chat asks", || chats.state(chat).unwrap().pending.len() == 1).await;
        chats.send(chat, "and then this", &[]).unwrap();
        assert_eq!(chats.state(chat).unwrap().queued.len(), 1);
        h.mini.pause_on_log(&mira.id).unwrap();
        h.mini.set_team_sync(&ws(&h.mini), false).unwrap();
        h.sync();
        assert!(h.book.list_team()[0].paused);
        wait_until("the turn stops", || chats.state(chat).unwrap().pending.is_empty()).await;
        wait_until("the queue empties", || chats.state(chat).unwrap().queued.is_empty()).await;
    }

    /// X127: with nothing else changed, the agent goes on as team sync turns
    /// off, and answers the next message.
    #[tokio::test]
    async fn an_agent_goes_on_as_team_sync_turns_off() {
        let (h, mira, chat, chats) = running_on_book().await;
        let agent = chats.agent_pid(chat);
        assert!(agent.is_some());
        h.mini.set_team_sync(&ws(&h.mini), false).unwrap();
        h.sync();
        assert_eq!(h.book.list_team()[0].home, None);
        assert_eq!(chats.agent_pid(chat), agent);
        chats.send(chat, "hi", &[]).unwrap();
        wait_until("it answers", || chats.state(chat).unwrap().status == "done").await;
        assert_eq!((chats.agent_pid(chat), starts(&h.book, &mira.id).len()), (agent, 1));
    }

    /// Mira, whose home is the MacBook, working in #board-search there and
    /// in no other chat: gives her chat.
    async fn in_a_channel_on_book(instructions: &str) -> (Hosts, Teammate, TerminalId, Arc<crate::chat::runtime::ChatManager>) {
        let h = hosts().await;
        let mira = h.book.hire_teammate(TeamHire { workspace: ws(&h.book), name: "Mira".into(), role: "Reviewer".into(), instructions: instructions.into(), ..Default::default() }).unwrap();
        h.book.update_teammate(TeamUpdate { id: mira.id.clone(), connectors: Some(vec!["linear".into()]), edits_team: Some(true), board_changes: Some(true), ..Default::default() }, Path::new("/opt/moonlet")).unwrap();
        h.mini.set_team_sync(&ws(&h.mini), true).unwrap();
        h.sync();
        let c = channel_of(&h.book, &mira).await;
        post(&h.book, &c.id, "@Mira build it");
        assert_eq!(titles(&h.book), ["Mira · #board-search"]);
        let chats = h.book.chats.get().unwrap().clone();
        let chat = running(&h.book)[0].0;
        (h, mira, chat, chats)
    }

    /// X127, ADR 0017: a pause from another host stops the turn of a
    /// channel chat too, and drops what waited in it.
    #[tokio::test]
    async fn a_pause_from_another_host_stops_the_turn_of_a_channel_chat() {
        let (h, mira, chat, chats) = in_a_channel_on_book("run a command").await;
        wait_until("the chat asks", || chats.state(chat).unwrap().pending.len() == 1).await;
        chats.send(chat, "and then this", &[]).unwrap();
        assert_eq!(chats.state(chat).unwrap().queued.len(), 1);

        h.air.pause_on_log(&mira.id).unwrap();
        h.sync();
        wait_until("the turn stops", || {
            let st = chats.state(chat).unwrap();
            st.pending.is_empty() && st.status != "working" && st.status != "blocked"
        })
        .await;
        wait_until("the queue empties", || chats.state(chat).unwrap().queued.is_empty()).await;
    }

    /// X127, ADR 0017: access narrowed on another host ends the agent of a
    /// channel chat now; widened, it starts again at the next message.
    #[tokio::test]
    async fn access_narrowed_elsewhere_ends_the_agent_of_a_channel_chat_now() {
        let (h, mira, chat, chats) = in_a_channel_on_book("").await;
        wait_until("its agent starts", || starts(&h.book, &mira.id).len() == 1).await;
        let connectors = |names: &[&str]| serde_json::json!({ "connectors": names }).as_object().unwrap().clone();
        h.mini.update_teammate_on_log(&mira.id, &connectors(&[])).unwrap();
        h.sync();
        assert_eq!(chats.agent_pid(chat), None, "ended now");
        chats.send(chat, "hi", &[]).unwrap();
        wait_until("it starts again", || starts(&h.book, &mira.id).len() == 2).await;
        assert!(!starts(&h.book, &mira.id)[1].contains("mcp__linear__*"));

        h.mini.update_teammate_on_log(&mira.id, &connectors(&["github"])).unwrap();
        h.sync();
        assert!(chats.agent_pid(chat).is_some(), "left running");
        chats.send(chat, "hi again", &[]).unwrap();
        wait_until("it starts again", || starts(&h.book, &mira.id).len() == 3).await;
        assert!(starts(&h.book, &mira.id)[2].contains("mcp__github__*"));
    }

    /// X127, ADR 0017: a write folder given on its home is a channel chat's
    /// from its next message, and a change its channel chat cannot take is
    /// not saved.
    #[tokio::test]
    async fn a_channel_chat_takes_new_write_folders_and_a_change_it_cannot_take_is_not_saved() {
        let (h, mira, chat, chats) = in_a_channel_on_book("").await;
        let bin = Path::new("/opt/moonlet");
        wait_until("its first turn ends", || chats.state(chat).is_ok_and(|st| st.status == "done")).await;
        let notes = tempfile::tempdir().unwrap();
        let dir = notes.path().canonicalize().unwrap().display().to_string();
        h.book.update_teammate(TeamUpdate { id: mira.id.clone(), write_dirs: Some(vec![dir.clone()]), ..Default::default() }, bin).unwrap();
        chats.send(chat, "hi", &[]).unwrap();
        wait_until("it starts again", || starts(&h.book, &mira.id).len() == 2).await;
        assert!(starts(&h.book, &mira.id)[1].contains(&dir));
        wait_until("its turn ends", || chats.state(chat).is_ok_and(|st| st.status == "done")).await;

        // Its folder is gone and cannot be made again.
        let own = h.book.team_root().join(&mira.id);
        std::fs::remove_dir_all(&own).unwrap();
        std::fs::write(&own, "in the way").unwrap();
        let err = h.book.update_teammate(TeamUpdate { id: mira.id.clone(), connectors: Some(vec![]), ..Default::default() }, bin).unwrap_err();
        assert!(err.to_string().starts_with("Mira's chat cannot take the change, so nothing was saved"), "{err}");
        assert_eq!(h.book.list_team()[0].connectors, ["linear"]);
    }

    /// X127: a channel chat's token names its teammate, not what it may do:
    /// what another host takes away is refused from then on.
    #[tokio::test]
    async fn what_is_taken_away_is_refused_to_a_running_channel_chat() {
        let (h, mira, chat, _chats) = in_a_channel_on_book("").await;
        let token = h.book.team.token(&mira.id).unwrap();
        let project = h.book.list_projects()[0].name.clone();
        let opens = |name: &str| h.book.channel_teammate_create(chat, &token, methods::ChannelTeammateCreate { terminal: chat, token: token.clone(), name: name.into(), projects: vec![project.clone()], goal: String::new(), teammates: vec![], task: None });
        let changes = |field: &str, value: serde_json::Value| {
            h.mini.update_teammate_on_log(&mira.id, serde_json::json!({ field: value }).as_object().unwrap()).unwrap();
            h.sync();
        };
        let leave = || h.book.teammate_task_workspace(chat, &token, "create").unwrap().2;
        opens("Filters").unwrap();
        h.book.team_show(chat, &token, "Mira").unwrap();
        assert_eq!(leave(), crate::team::TaskLeave::Allowed);

        changes("board_changes", serde_json::json!(false));
        assert_eq!(leave(), crate::team::TaskLeave::AskFirst);
        changes("edits_team", serde_json::json!(false));
        assert_eq!(h.book.team_show(chat, &token, "Mira").unwrap_err().to_string(), "Mira may not change teammates' profiles: the user turns that on in Mira's Profile");
        changes("all_projects", serde_json::json!(false));
        assert_eq!(opens("Sorting").unwrap_err().to_string(), format!("Mira may not work in {project}"));
        h.mini.pause_on_log(&mira.id).unwrap();
        h.sync();
        assert_eq!(posts_as_mira(&h.book, chat, &token).unwrap_err().to_string(), "Mira is paused");
    }

    /// The posts of channel `c` on `m` by moonlet, oldest first.
    fn notices(m: &SessionManager, c: &str) -> Vec<String> {
        let all = m.channel_read(methods::ChannelRead { id: c.into(), before: None, kinds: vec![], waiting: false, limit: None }).unwrap();
        all.into_iter().filter(|p| p.author == moonlet_proto::types::Author::Moonlet).map(|p| p.text).collect()
    }

    /// X127, X145: a post that names teammates whose home is elsewhere
    /// stands and wakes none of them; the channel says why, once a post.
    /// Nothing waits for them, and one that runs here is woken.
    #[tokio::test]
    async fn a_post_naming_teammates_that_run_elsewhere_wakes_none_and_says_where_they_run() {
        let h = hosts().await;
        let bin = Path::new("/opt/moonlet");
        let (mira, noa, bob) = (hire(&h.book, "Mira"), hire(&h.book, "Noa"), hire(&h.book, "Bob"));
        h.mini.set_team_sync(&ws(&h.mini), true).unwrap();
        h.sync();
        let c = channel_of(&h.book, &mira).await;
        h.book.channel_update(methods::ChannelUpdate { pause_after: None, id: c.id.clone(), name: None, goal: None, teammates: Some(vec![mira.id.clone(), noa.id.clone(), bob.id.clone()]) }).unwrap();
        let before = notices(&h.book, &c.id).len();
        h.mini.move_home(&mira.id, "air", 1).unwrap();
        h.mini.move_home(&noa.id, "mini", 1).unwrap();
        h.air.pause_on_log(&noa.id).unwrap();
        h.sync();

        post(&h.book, &c.id, "@Mira @Noa @Bob build it");
        assert_eq!(notices(&h.book, &c.id)[before..], ["Mira was not woken: it runs on Air. Noa was not woken: it runs on Studio mini."]);
        assert_eq!(titles(&h.book), ["Bob · #board-search"]);
        // Nothing was kept for them to be sent later.
        for (id, epoch) in [(&mira.id, 2), (&noa.id, 2)] {
            h.mini.move_home(id, "book", epoch).unwrap();
        }
        h.sync();
        confirm(&h.book, &mira.id, 3).unwrap();
        confirm(&h.book, &noa.id, 3).unwrap();
        h.book.update_teammate(TeamUpdate { id: noa.id.clone(), paused: Some(false), ..Default::default() }, bin).unwrap();
        h.book.catch_up(bin);
        assert_eq!(titles(&h.book), ["Bob · #board-search"]);
        assert_eq!(notices(&h.book, &c.id).len(), before + 1);
    }

    /// X127, X145: so does a message that names nobody, for whom the user
    /// last talked with: it wakes none that runs elsewhere or waits for the
    /// user's word, nor anyone else instead, and says so once.
    #[tokio::test]
    async fn a_message_naming_nobody_wakes_none_that_runs_elsewhere_and_says_so_once() {
        let h = hosts().await;
        let bin = Path::new("/opt/moonlet");
        let (mira, noa, bob) = (hire(&h.book, "Mira"), hire(&h.book, "Noa"), hire(&h.book, "Bob"));
        h.mini.set_team_sync(&ws(&h.mini), true).unwrap();
        h.sync();
        let c = channel_of(&h.book, &mira).await;
        h.book.channel_update(methods::ChannelUpdate { pause_after: None, id: c.id.clone(), name: None, goal: None, teammates: Some(vec![mira.id.clone(), noa.id.clone(), bob.id.clone()]) }).unwrap();
        post(&h.book, &c.id, "@Mira @Noa build it");
        assert_eq!(titles(&h.book), ["Mira · #board-search", "Noa · #board-search"]);
        let before = notices(&h.book, &c.id).len();
        h.mini.move_home(&mira.id, "air", 1).unwrap();
        h.mini.move_home(&noa.id, "mini", 1).unwrap();
        h.sync();

        post(&h.book, &c.id, "Does it filter by owner?");
        assert_eq!(notices(&h.book, &c.id)[before..], ["Mira was not woken: it runs on Air. Noa was not woken: it runs on Studio mini."]);
        assert_eq!(titles(&h.book), Vec::<String>::new());
        assert!(h.book.channel_list(None).remove(0).chats.is_empty());

        h.mini.move_home(&mira.id, "book", 2).unwrap();
        h.sync();
        post(&h.book, &c.id, "And by state?");
        assert_eq!(notices(&h.book, &c.id)[before + 1..], ["Mira was not woken: it waits for your confirmation on this Mac. Noa was not woken: it runs on Studio mini."]);
        confirm(&h.book, &mira.id, 3).unwrap();
        h.book.catch_up(bin);
        assert_eq!(titles(&h.book), Vec::<String>::new(), "something waited");
        post(&h.book, &c.id, "Go on");
        assert_eq!(titles(&h.book), ["Mira · #board-search"]);
        assert_eq!(notices(&h.book, &c.id)[before + 2..], ["Noa was not woken: it runs on Studio mini."]);
    }

    /// X127, X145: a message that names nobody wakes no teammate that has no
    /// home yet, as team sync turns on.
    #[tokio::test]
    async fn a_message_naming_nobody_wakes_none_that_waits_for_a_home() {
        let h = hosts().await;
        let mira = hire(&h.book, "Mira");
        let c = channel_of(&h.book, &mira).await;
        post(&h.book, &c.id, "@Mira build it");
        h.mini.set_team_sync(&ws(&h.mini), true).unwrap();
        h.book.apply_account(h.mini.account_changes_for(&h.book.account_version()));
        post(&h.book, &c.id, "And test it");
        assert_eq!(notices(&h.book, &c.id), ["Mira was not woken: it waits for the central host to confirm its home."]);
        assert_eq!(titles(&h.book), Vec::<String>::new());

        h.sync();
        h.book.catch_up(Path::new("/opt/moonlet"));
        assert_eq!(titles(&h.book), Vec::<String>::new(), "something waited");
        post(&h.book, &c.id, "Go on");
        assert_eq!(titles(&h.book), ["Mira · #board-search"]);
    }

    /// X127, X145: a message that names nobody waits for a teammate paused
    /// on another host, and says so as it comes. For one paused whose home is
    /// elsewhere nothing waits.
    #[tokio::test]
    async fn a_message_naming_nobody_waits_for_a_paused_teammate_only_on_its_home() {
        let (h, mira, chat, chats) = in_a_channel_on_book("").await;
        let bin = Path::new("/opt/moonlet");
        let c = h.book.channel_list(None).remove(0).channel;
        let heard = |chat: TerminalId, text: &str| {
            let st = chats.state(chat).unwrap();
            st.items.iter().any(|i| i.kind == "user" && i.text.contains(text)) || st.queued.iter().any(|q| q.text.contains(text))
        };
        let resume = || h.book.update_teammate(TeamUpdate { id: mira.id.clone(), paused: Some(false), ..Default::default() }, bin).unwrap();
        h.air.pause_on_log(&mira.id).unwrap();
        h.sync();
        post(&h.book, &c.id, "And test it");
        assert!(!heard(chat, "And test it"));
        resume();
        assert!(heard(chat, "> And test it\n\nThis message names nobody."));
        assert_eq!(notices(&h.book, &c.id), Vec::<String>::new());

        h.sync();
        h.air.pause_on_log(&mira.id).unwrap();
        h.mini.move_home(&mira.id, "air", 1).unwrap();
        h.sync();
        post(&h.book, &c.id, "Ship it");
        assert_eq!(notices(&h.book, &c.id), ["Mira was not woken: it runs on Air."]);
        h.mini.move_home(&mira.id, "book", 2).unwrap();
        h.sync();
        confirm(&h.book, &mira.id, 3).unwrap();
        resume();
        h.book.catch_up(bin);
        assert_eq!(titles(&h.book), Vec::<String>::new(), "something waited");
    }

    /// X127, X145: a home that moves away as a message that names nobody is
    /// on its way to the teammate: it starts no chat, and the channel says so.
    #[tokio::test]
    async fn a_message_naming_nobody_that_comes_as_the_home_moves_away_starts_no_chat() {
        let h = hosts().await;
        let mira = hire(&h.book, "Mira");
        h.mini.set_team_sync(&ws(&h.mini), true).unwrap();
        h.sync();
        let c = channel_of(&h.book, &mira).await;
        h.mini.move_home(&mira.id, "air", 1).unwrap();
        let (book, mini) = (h.book.clone(), h.mini.clone());
        crate::session::between_check_and_write_runs(crate::session::LocalWrite::Wake, &ws(&h.book), move || {
            book.apply_account(mini.account_changes_for(&book.account_version()));
        });
        post(&h.book, &c.id, "Build it");
        assert_eq!(notices(&h.book, &c.id), ["Mira was not woken: it runs on Air."]);
        assert_eq!(titles(&h.book), Vec::<String>::new());
    }

    /// X127, X145: an answer and a decision that would wake their teammate
    /// say the same.
    #[tokio::test]
    async fn an_answer_and_a_decision_for_a_teammate_that_runs_elsewhere_say_so() {
        let (h, mira, chat, _chats) = in_a_channel_on_book("").await;
        let bin = Path::new("/opt/moonlet");
        let token = h.book.team.token(&mira.id).unwrap();
        let c = h.book.channel_list(None).remove(0).channel;
        let says = |kind: moonlet_proto::types::PostKind, text: &str| {
            let said = methods::ChannelTeammatePost { terminal: chat, token: token.clone(), channel: "board-search".into(), text: text.into(), kind: Some(kind), to: vec![], options: vec![], files: vec![] };
            h.book.channel_teammate_post(chat, &token, said, bin).unwrap()
        };
        let (ask, decision) = (says(moonlet_proto::types::PostKind::Ask, "One screen or three?"), says(moonlet_proto::types::PostKind::Decision, "One screen."));
        h.mini.move_home(&mira.id, "air", 1).unwrap();
        h.sync();
        h.book.channel_answer(methods::ChannelAnswer { id: c.id.clone(), post: ask.id, option: None, text: Some("One.".into()) }, bin).unwrap();
        h.book.channel_decide(methods::ChannelDecide { id: c.id.clone(), post: decision.id, approve: true }, bin).unwrap();
        assert_eq!(notices(&h.book, &c.id), ["Mira was not woken: it runs on Air.", "Mira was not woken: it runs on Air."]);
        assert_eq!(titles(&h.book), Vec::<String>::new());
    }

    /// X127, ADR 0017: a home moved back waits for the user's word there. A
    /// post meanwhile says so; from then on the next post naming the
    /// teammate, still in the channel, starts one new chat, which answers.
    #[tokio::test]
    async fn a_home_moved_back_and_confirmed_answers_the_next_post_in_one_new_chat() {
        let (h, mira, chat, chats) = in_a_channel_on_book("").await;
        let c = h.book.channel_list(None).remove(0).channel;
        h.mini.move_home(&mira.id, "air", 1).unwrap();
        h.sync();
        h.mini.move_home(&mira.id, "book", 2).unwrap();
        h.sync();
        post(&h.book, &c.id, "@Mira are you there?");
        assert_eq!(notices(&h.book, &c.id), ["Mira was not woken: it waits for your confirmation on this Mac."]);
        assert_eq!(titles(&h.book), Vec::<String>::new());

        confirm(&h.book, &mira.id, 3).unwrap();
        assert_eq!(titles(&h.book), Vec::<String>::new());
        post(&h.book, &c.id, "@Mira go on");
        post(&h.book, &c.id, "@Mira and test it");
        assert_eq!(titles(&h.book), ["Mira · #board-search"]);
        let again = running(&h.book)[0].0;
        assert_ne!(again, chat);
        assert_eq!(h.book.channel(&c.id).unwrap().teammates, [mira.id.clone()]);
        wait_until("it answers", || chats.state(again).is_ok_and(|st| st.items.iter().any(|i| i.kind == "assistant"))).await;
        assert_eq!(notices(&h.book, &c.id).len(), 1);
    }

    /// X127, ADR 0017: each host takes a teammate let go on another out of
    /// its own channels, and each channel says so once.
    #[tokio::test]
    async fn a_teammate_let_go_on_another_host_leaves_the_channels_of_every_host_once() {
        let h = hosts().await;
        let (mira, noa) = (hire(&h.book, "Mira"), hire(&h.mini, "Noa"));
        h.mini.set_team_sync(&ws(&h.mini), true).unwrap();
        h.sync();
        let on_book = channel_of(&h.book, &mira).await;
        let on_mini = channel_of(&h.mini, &noa).await;
        h.mini.move_home(&mira.id, "air", 1).unwrap();
        h.sync();
        assert_eq!(h.book.channel(&on_book.id).unwrap().teammates, [mira.id.clone()], "a home moved away keeps it in");

        h.mini.let_go_teammate(&mira.id).unwrap();
        h.book.let_go_teammate(&noa.id).unwrap();
        h.sync();
        for m in h.all() {
            m.sync_team();
        }
        h.sync();
        assert_eq!(h.book.channel(&on_book.id).unwrap().teammates, Vec::<String>::new());
        assert_eq!(notices(&h.book, &on_book.id), ["Mira was let go and left the channel."]);
        assert_eq!(h.mini.channel(&on_mini.id).unwrap().teammates, Vec::<String>::new());
        assert_eq!(notices(&h.mini, &on_mini.id), ["Noa was let go and left the channel."]);
    }

    /// X127, X145: a channel takes in only teammates that run on its host,
    /// and says where the others do. One in it whose home moved since stays.
    #[tokio::test]
    async fn a_channel_takes_in_only_teammates_that_run_on_its_host() {
        let h = hosts().await;
        let (mira, noa) = (hire(&h.book, "Mira"), hire(&h.air, "Noa"));
        h.mini.set_team_sync(&ws(&h.mini), true).unwrap();
        h.sync();
        let c = channel_of(&h.book, &mira).await;
        let refused = "Noa runs on Air; channels reach only the teammates of this host for now";
        let made = methods::ChannelCreate { workspace: ws(&h.book), name: "Search QA".into(), projects: c.projects.clone(), goal: String::new(), teammates: vec![mira.id.clone(), noa.id.clone()], task: None };
        assert_eq!(h.book.channel_create(made).unwrap_err().to_string(), refused);
        let with = |ids: Vec<String>| h.book.channel_update(methods::ChannelUpdate { pause_after: None, id: c.id.clone(), name: None, goal: None, teammates: Some(ids) });
        assert_eq!(with(vec![mira.id.clone(), noa.id.clone()]).unwrap_err().to_string(), refused);

        h.mini.move_home(&mira.id, "air", 1).unwrap();
        h.mini.move_home(&noa.id, "book", 1).unwrap();
        h.sync();
        confirm(&h.book, &noa.id, 2).unwrap();
        assert_eq!(with(vec![mira.id.clone(), noa.id.clone()]).unwrap().teammates, [mira.id, noa.id]);
    }

    /// X127, X145: a teammate's Memory tab leaves out the files of its
    /// channels' posts, which stay on this host.
    #[tokio::test]
    async fn a_teammates_memory_leaves_out_the_files_of_its_channels() {
        let h = hosts().await;
        let noa = hire(&h.book, "Noa");
        put(&h.book, &format!("{}/channel-files/mock.png", noa.id), "png");
        put(&h.book, &format!("{}/.claude/settings.json", noa.id), "{}");
        h.mini.set_team_sync(&ws(&h.mini), true).unwrap();
        h.sync();
        assert_eq!(h.book.team_memory(&noa.id).unwrap().not_synced, [".claude/"]);
    }

    /// X127, ADR 0017: a home that moves while a chat of the teammate is
    /// starting, after the check of where it runs, leaves no chat here:
    /// neither its own nor one for a channel.
    #[tokio::test]
    async fn a_home_that_moves_as_a_chat_starts_leaves_no_chat_behind() {
        let h = hosts().await;
        let bin = Path::new("/opt/moonlet");
        let mira = hire(&h.book, "Mira");
        h.mini.set_team_sync(&ws(&h.mini), true).unwrap();
        h.sync();
        let c = channel_of(&h.book, &mira).await;
        let starts: [&dyn Fn(); 2] = [&|| drop(h.book.teammate_chat(&mira.id, bin)), &|| post(&h.book, &c.id, "@Mira build it")];
        for (start, epoch) in starts.into_iter().zip([1, 3]) {
            h.mini.move_home(&mira.id, "air", epoch).unwrap();
            let moved = switch_reaches_book_during(&h, crate::session::LocalWrite::ChatStart);
            start();
            moved.lock().unwrap().take().expect("the home moved during the start").join().unwrap();
            assert_eq!(h.book.list_team()[0].home.as_deref(), Some("air"));
            assert_eq!(titles(&h.book), Vec::<String>::new());
            h.mini.move_home(&mira.id, "book", epoch + 1).unwrap();
            h.sync();
            confirm(&h.book, &mira.id, epoch + 2).unwrap();
        }
    }

    /// One thing the user did to teammate `mate`: `field` is now `value`.
    /// `over` holds what the host it was done on had heard of by then: an
    /// edit two hosts made without hearing of each other's has no order.
    struct Did {
        mate: usize,
        field: String,
        value: String,
        /// The teammate, also once it counts no more (`mate` is none then).
        of: usize,
        /// The host it was done on.
        by: usize,
        over: BTreeSet<usize>,
    }

    /// A teammate as the user knows it: where it was hired, the last home
    /// they chose with its number, and the homes they confirmed.
    struct Mate {
        id: String,
        hired_on: usize,
        home: Option<(usize, u64)>,
        confirmed: BTreeSet<(usize, u64)>,
        let_go: bool,
        /// Team sync was on since it was hired, so a central host may have
        /// given it a home; and it surely did, as all hosts heard since.
        may_have: bool,
        has: bool,
        /// Another central host took over since it had a home: until the user
        /// chooses again it has none, and its access may be narrower since.
        asked: bool,
        /// A resume from before that, or of a central host that left, counts
        /// no more.
        resume_over: bool,
    }

    /// A host of the random test: awake or away, and whether its team can
    /// be saved.
    struct Mac {
        // Dropped before the folder it is in.
        not_saved: Option<NotSaved>,
        dir: tempfile::TempDir,
        m: Arc<SessionManager>,
        awake: bool,
        /// Has the central host's log since the last move or central host.
        heard: bool,
        /// The central host it links to, or is itself.
        central: usize,
        /// What the user did that its list shows, and what its log holds.
        knows: BTreeSet<usize>,
        log: BTreeSet<usize>,
        /// What it heard with team sync on and could not save: what narrows
        /// counts there once it can, the rest may.
        due: BTreeSet<usize>,
        /// The teammates it listed when last looked at.
        lists: BTreeSet<usize>,
        /// Those of them that waited for a choice then.
        asks: BTreeSet<usize>,
        /// Done here alone on teammates that left since: sent once team sync
        /// is on.
        aside: BTreeSet<usize>,
        /// As the central host: the time of its last term, and what counted
        /// before another took its place, until it hears of that.
        term: (u64, u32),
        counted: Option<(Vec<usize>, Vec<Asked>)>,
    }

    /// A teammate's home as the user knows it, and what [`Mate`] says of it.
    type Asked = (Option<(usize, u64)>, bool, bool, bool);

    /// Three hosts, one of them the central host, and the plain model of
    /// what the user did on them, in order.
    struct Random {
        seed: u64,
        next: u64,
        macs: Vec<Mac>,
        /// The three hosts of the account now, the central host first.
        live: Vec<usize>,
        mates: Vec<Mate>,
        did: Vec<Did>,
        steps: Vec<String>,
        made: usize,
        /// A host new to the account became the central host.
        new_host: bool,
        /// The central host changes also while a host is away or cannot save
        /// its team; one away links to the new one as it is back.
        roams: bool,
        /// And they go back to one that never heard of the change, a host is
        /// its own central host for a while, and access never set at the hire
        /// is set later.
        wide: bool,
        /// How much was done each time team sync was turned on, and on which
        /// central host.
        ons: Vec<(usize, usize)>,
        /// What was done, in the order it counts: one made with team sync off
        /// counts from when it is sent, but for what its host knew by then.
        sent: Vec<usize>,
        /// What was done on a host with team sync off.
        alone: BTreeSet<usize>,
    }

    /// The seeds that failed once, or fail with a fix missing.
    const FAILED_ONCE: [u64; 112] = [
        1, 2, 6, 12, 19, 32, 34, 40, 41, 42, 46, 47, 50, 52, 56, 57,
        58, 63, 70, 82, 87, 89, 91, 101, 103, 112, 128, 131, 142, 147, 149, 150,
        152, 158, 167, 169, 180, 190, 196, 197, 203, 206, 209, 217, 219, 229, 262, 263,
        278, 332, 367, 392, 595, 630, 635, 663, 680, 690, 753, 764, 766, 861, 1104, 1128,
        1339, 1371, 1425, 1427, 1538, 1649, 1678, 1823, 1849, 2140, 2154, 2259, 2370, 2532, 2675, 2694,
        2813, 2879, 3018, 3094, 3170, 3286, 3352, 3500, 3577, 3798, 3912, 3927, 4213, 4250, 4418, 4420,
        4425, 4581, 4774, 4980, 5314, 5399, 5443, 5912, 6589, 6598, 7202, 7956, 8032, 9564, 14170,
        25828,
    ];
    /// Those that did where the central host changes with hosts away.
    const FAILED_ROAMING: [u64; 247] = [
        8, 51, 57, 73, 77, 80, 86, 108, 127, 133, 134, 154, 164, 206, 211, 232,
        265, 273, 287, 307, 318, 357, 369, 374, 378, 382, 387, 392, 431, 444, 466, 488,
        503, 512, 518, 525, 532, 557, 558, 564, 570, 574, 632, 661, 678, 691, 698, 724,
        730, 786, 805, 813, 818, 820, 853, 907, 909, 920, 942, 951, 981, 1042, 1081, 1096,
        1116, 1207, 1223, 1258, 1282, 1403, 1434, 1481, 1490, 1541, 1569, 1571, 1580, 1618, 1622, 1639,
        1707, 1761, 1764, 1769, 1798, 1805, 1830, 1835, 1866, 1895, 1917, 1939, 1962, 1976, 2020, 2031,
        2058, 2116, 2131, 2212, 2251, 2272, 2313, 2336, 2340, 2391, 2405, 2409, 2419, 2433, 2454, 2521,
        2530, 2537, 2543, 2546, 2562, 2593, 2625, 2642, 2655, 2669, 2729, 2749, 2774, 2786, 2788, 2790,
        2799, 2803, 2816, 2831, 2854, 2873, 2881, 2928, 2939, 2951, 2960, 2964, 3002, 3018, 3059, 3061,
        3077, 3097, 3127, 3180, 3216, 3227, 3232, 3244, 3267, 3274, 3284, 3290, 3299, 3358, 3359, 3373,
        3391, 3415, 3437, 3466, 3484, 3510, 3528, 3608, 3676, 3696, 3714, 3715, 3758, 3807, 3812, 3818,
        3846, 3854, 3921, 3957, 3959, 3978, 3979, 3980, 4000, 4002, 4027, 4028, 4029, 4057, 4089, 4107,
        4126, 4130, 4192, 4204, 4264, 4365, 4408, 4428, 4444, 4447, 4459, 4494, 4495, 4498, 4527, 4532,
        4601, 4602, 4613, 4616, 4619, 4655, 4657, 4660, 4710, 4718, 4729, 4782, 4796, 4808, 4814, 4815,
        4880, 4883, 4889, 4958, 4983, 4995, 5026, 5054, 5091, 6301, 7406, 7709, 7916, 7994, 9772, 13930,
        16375, 18616, 21481, 21774, 22435, 26352,
        69912,
    ];

    /// And of those where the Macs go back to a central host that never heard.
    const FAILED_WIDE: [u64; 66] = [
        41000, 41002, 41006, 41007, 41008, 41020, 41037, 41066, 41098, 41129, 41193, 41218, 41261, 41300,
        41464, 41489, 42314, 42391, 42572, 42597, 43028, 43043, 43047, 43066, 43110, 43115, 43128, 43143,
        43144, 43148, 43166, 43198, 43225, 43229, 43236, 43257, 43263, 43271, 43285, 43303, 43354, 43399,
        43404, 43411, 43416, 43421, 44064, 44231, 44487, 44994, 46090, 46110, 46132, 46255, 44444, 45377,
        70491, 71900, 73988, 74165, 74234, 91012, 91631, 91703, 93884, 94622,
    ];

    const NAMES: [&str; 8] = ["mini", "book", "air", "studio", "tower", "cube", "rack", "loft"];

    impl Random {
        async fn new(seed: u64, roams: bool, wide: bool) -> Self {
            let mut r = Random { roams, wide, seed, next: seed, macs: vec![], live: vec![0, 1, 2], mates: vec![], did: vec![], steps: vec![], made: 0, new_host: false, ons: vec![], sent: vec![], alone: BTreeSet::new() };
            for _ in 0..3 {
                r.join().await;
            }
            for i in [1, 2] {
                r.macs[i].m.set_central_account(Some("mini".into()));
            }
            r.macs[0].m.set_central_here(true);
            r.macs[0].m.referee_permissions(None);
            r.exchange();
            r.macs[0].term = r.own_term(0);
            r
        }

        async fn join(&mut self) -> usize {
            let name = NAMES[self.macs.len()];
            let (dir, m, _) = host(name).await;
            m.name_member(name);
            m.set_central_here(false);
            self.macs.push(Mac { dir, m, awake: true, not_saved: None, heard: true, central: if self.macs.len() < 3 { 0 } else { self.macs.len() }, knows: BTreeSet::new(), log: BTreeSet::new(), due: BTreeSet::new(), lists: BTreeSet::new(), asks: BTreeSet::new(), aside: BTreeSet::new(), term: (0, 0), counted: None });
            self.macs.len() - 1
        }

        /// A number below `n` (splitmix64), the same for a seed each time.
        fn below(&mut self, n: usize) -> usize {
            self.next = self.next.wrapping_add(0x9e37_79b9_7f4a_7c15);
            let mut z = self.next;
            z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            ((z ^ (z >> 31)) % n as u64) as usize
        }

        fn say(&mut self, what: String) {
            self.steps.push(what);
        }

        fn fail(&self, why: String) -> ! {
            panic!("seed {}: {why}\n  {}", self.seed, self.steps.join("\n  "));
        }

        fn central(&self) -> &Arc<SessionManager> {
            &self.macs[self.live[0]].m
        }

        fn ws(&self) -> String {
            ws(&self.macs[0].m)
        }

        fn on(&self) -> bool {
            self.central().team_sync_enabled(&self.ws())
        }

        fn listed(&self, mac: usize, mate: usize) -> Option<Teammate> {
            self.macs[mac].m.list_team().into_iter().find(|t| t.id == self.mates[mate].id)
        }

        /// What host `mac` shows of `field` of a teammate as listed there.
        fn shown(t: &Teammate, field: &str) -> String {
            match field {
                "instructions" => t.instructions.clone(),
                "paused" => t.paused.to_string(),
                "connectors" => t.connectors.join(","),
                "chat_mode" => t.chat_mode.clone().unwrap_or("manual".into()),
                "mode" => t.mode.clone().unwrap_or("manual".into()),
                "max_sessions" => t.max_sessions.unwrap_or(0).to_string(),
                "all_projects" => t.all_projects.to_string(),
                routine => t.routines.iter().find(|r| r.name == routine).map(|r| r.text.clone()).unwrap_or_default(),
            }
        }

        fn is_access(field: &str) -> bool {
            ["connectors", "chat_mode", "mode", "max_sessions", "all_projects"].contains(&field)
        }

        /// Whether access `shown` of `field` reaches no further than `set`.
        fn within(field: &str, shown: &str, set: &str) -> bool {
            let rank = |m: &str| ["manual", "acceptEdits", "auto"].iter().position(|o| *o == m).unwrap();
            let limit = |n: &str| n.parse::<u32>().unwrap().wrapping_sub(1);
            match field {
                "connectors" => shown.split(',').all(|c| c.is_empty() || set.split(',').any(|s| s == c)),
                "max_sessions" => limit(shown) <= limit(set),
                "all_projects" => shown == "false" || set == "true",
                _ => rank(shown) <= rank(set),
            }
        }

        /// The time of host `i`'s own last word that it is the central host.
        fn own_term(&self, i: usize) -> (u64, u32) {
            let log = self.macs[i].m.account_changes_for(&Default::default());
            let own = |c: &&Change| c.kind == "referee" && c.id == NAMES[i] && c.stamp.member.starts_with(&format!("{}.", NAMES[i])) && matches!(&c.op, moonlet_proto::types::ChangeOp::Set { field, .. } if field == "since");
            log.iter().filter(own).map(|c| (c.stamp.ms, c.stamp.n)).max().unwrap_or_default()
        }

        /// Whether the log of host `at` says that another host took the place
        /// of central host `c` since its last term.
        fn replaced(&self, at: usize, c: usize) -> bool {
            let by_another = |r: &Change| matches!(&r.op, moonlet_proto::types::ChangeOp::Set { field, value } if field == "replaced_by" && value.as_str().is_some_and(|by| by != NAMES[c]));
            self.macs[at].m.account_changes_for(&Default::default()).iter().any(|r| r.kind == "referee" && r.id == NAMES[c] && (r.stamp.ms, r.stamp.n) >= self.macs[c].term && by_another(r))
        }

        /// The central host heard that another had taken its place: no home it
        /// gave before counts.
        fn hears(&mut self) {
            let c = self.live[0];
            if self.wide && self.replaced(c, c) {
                self.say(format!("{} hears that it was replaced", NAMES[c]));
                self.homes_over();
                self.unheard();
            }
            self.macs[c].term = self.own_term(c);
            self.macs[c].counted = None;
        }

        fn note(&mut self, mac: usize, mate: usize, field: &str, value: String) {
            let over = self.macs[mac].knows.clone();
            self.macs[mac].knows.insert(self.did.len());
            self.did.push(Did { mate, of: mate, field: field.into(), value, by: mac, over });
            self.brings(mac);
            self.alone.extend(Some(self.did.len() - 1).filter(|d| !self.macs[mac].log.contains(d)));
        }

        /// The last home the user chose for `mate`, with its number, of the
        /// choices `among` holds.
        fn home(&self, mate: usize, among: impl Fn(usize) -> bool) -> Option<(usize, u64)> {
            let last = self.did.iter().enumerate().rfind(|(i, d)| d.mate == mate && d.field == "home" && among(*i))?;
            let (to, number) = last.1.value.split_once(' ')?;
            Some((to.parse().unwrap(), number.parse().unwrap()))
        }

        /// What the user set `field` of `mate` to last, of what `among` holds:
        /// one value, or each of those set on hosts that had not heard of the
        /// others.
        fn last(&self, mate: usize, field: &str, among: &BTreeSet<usize>) -> Vec<(usize, &str)> {
            let of: Vec<(usize, &Did)> = self.did.iter().enumerate().filter(|(i, d)| d.mate == mate && d.field == field && among.contains(i)).collect();
            of.iter().filter(|(i, _)| !of.iter().any(|(_, later)| later.over.contains(i))).map(|(i, d)| (*i, d.value.as_str())).collect()
        }

        /// Every awake member links to the central host, when that is awake.
        fn exchange(&mut self) {
            let c = self.live[0];
            if !self.macs[c].awake {
                return;
            }
            for _ in 0..2 {
                for i in self.live[1..].to_vec() {
                    if !self.macs[i].awake {
                        continue;
                    }
                    match self.macs[i].central == c {
                        true => self.link(i),
                        false => self.link_anew(i),
                    }
                    self.macs[i].heard = true;
                    if self.wide {
                        self.hears();
                    }
                }
            }
            self.macs[c].heard = true;
        }

        /// As the daemon links anew: the one before referees until the new
        /// one, asked for its log, names itself.
        fn link_anew(&mut self, i: usize) {
            let new = self.live[0];
            self.macs[i].m.set_central_here(false);
            self.macs[i].m.set_central_account(None);
            self.link_as(i, Some(NAMES[new]));
            self.macs[i].central = new;
            self.link(i);
            self.macs[i].counted = None;
            self.arrived(i);
        }

        /// Member `i` and the central host take each other's changes. One
        /// with team sync off keeps its teammates as its own, so it takes
        /// what others changed, and they what it did, once it is on again.
        fn link(&mut self, i: usize) {
            self.link_as(i, None);
        }

        /// As [`Self::link`], as the member hears that the central host is
        /// called `named`. The central host gets of it what was done there.
        fn link_as(&mut self, i: usize, named: Option<&str>) {
            let (c, ws) = (self.live[0], self.ws());
            let (central, m) = (self.macs[c].m.clone(), self.macs[i].m.clone());
            let was = m.team.is_synced(&ws);
            m.exchange_with(&central, named);
            // On for a moment, as an older word still counted, is on.
            if self.wide && [&m, &central].iter().any(|m| m.team.is_synced(&ws)) {
                self.mates.iter_mut().for_each(|m| m.may_have = true);
            }
            // Access changed on the log after team sync was turned on stays,
            // so one set here alone before is over as it is on here, but for
            // a narrower one.
            for (at, from) in [(i, c), (c, i)] {
                if !self.wide || !self.macs[at].m.team.is_synced(&ws) {
                    continue;
                }
                // On since the central host it knows turned it on, until it
                // has heard who that is now.
                let on = |by: Option<usize>| self.ons.iter().rfind(|(_, c)| by.is_none_or(|b| b == *c)).map_or(0, |(d, _)| *d);
                let on_at = on(None).min(on(Some(self.macs[at].central).filter(|b| self.ons.iter().any(|(_, c)| c == b))));
                let (knows, theirs) = (&self.macs[at].knows, self.sends(from, c));
                let since = |d: &usize| theirs.iter().any(|x| *x >= on_at && !knows.contains(x) && self.did[*x].of == self.did[*d].of && self.did[*x].field == self.did[*d].field && !Self::within(&self.did[*d].field, &self.did[*d].value, &self.did[*x].value));
                let gone: Vec<usize> = knows.difference(&self.macs[at].log).copied().filter(|d| Self::is_access(&self.did[*d].field) && since(d)).collect();
                for d in gone {
                    self.macs[at].knows.remove(&d);
                    (self.did[d].mate, self.did[d].of) = (usize::MAX, usize::MAX);
                }
            }
            let off = m.folder_turned_off(&crate::synced_store::TEAM, &ws);
            for (at, from) in [(i, c), (c, i)] {
                let heard: BTreeSet<usize> = self.macs[at].log.union(&self.sends(from, c)).copied().collect();
                self.brings_after(at, &heard);
            }
            for (at, from) in [(c, i), (i, c)] {
                let got = self.sends(from, c);
                self.macs[at].log.extend(got);
                self.brings(at);
            }
            if was && off {
                let all = self.macs[i].log.clone();
                self.macs[i].knows.extend(all);
            }
            [i, c].into_iter().for_each(|at| self.arrived(at));
        }

        /// One moved here while this host was away, or could not save its team,
        /// comes as the log has it.
        fn arrived(&mut self, at: usize) {
            let ws = self.ws();
            let lists: BTreeSet<usize> = (0..self.mates.len()).filter(|n| self.listed(at, *n).is_some()).collect();
            let mut new = &lists - &std::mem::replace(&mut self.macs[at].lists, lists.clone());
            let left: BTreeSet<usize> = self.macs[at].knows.difference(&self.macs[at].log).copied().filter(|d| self.did[*d].of < self.mates.len() && !lists.contains(&self.did[*d].of)).collect();
            self.macs[at].knows.retain(|d| !left.contains(d));
            self.macs[at].aside.extend(left);
            // One that waits follows the log, unless it was changed here alone.
            let alone: BTreeSet<usize> = self.macs[at].knows.difference(&self.macs[at].log).map(|d| self.did[*d].of).collect();
            let asks: BTreeSet<usize> = lists.iter().copied().filter(|n| self.listed(at, *n).is_some_and(|t| matches!(t.home_wait, Some(HomeWait::Choose { .. })))).collect();
            let before = std::mem::replace(&mut self.macs[at].asks, asks.clone());
            new.extend(asks.union(&before).filter(|n| lists.contains(n) && !alone.contains(n)));
            if !self.macs[at].m.team.is_synced(&ws) {
                let brought: Vec<usize> = self.macs[at].log.iter().copied().filter(|d| new.contains(&self.did[*d].mate)).collect();
                self.macs[at].knows.extend(brought);
            }
        }

        /// With team sync on, a host's list and its log hold the same. While
        /// it cannot save the team, only the log has what it did; and not even
        /// that while a routine of its own waits for its new id, which has to
        /// be saved first.
        fn brings(&mut self, i: usize) {
            self.brings_after(i, &BTreeSet::new());
        }

        /// Whether host `i` sends its change `d` not: access, once its home
        /// is another, or where it is no narrower than what was set since, or
        /// than what was set last while the teammate waits for a home.
        fn is_not_sent(&self, i: usize, d: usize, heard: &BTreeSet<usize>) -> bool {
            let did = &self.did[d];
            if did.of >= self.mates.len() || !Self::is_access(&did.field) {
                return false;
            }
            let knows = |x: &usize| self.macs[i].log.contains(x) || heard.contains(x);
            let moved = self.home(did.of, |x| knows(&x)).is_some_and(|(h, _)| h != i);
            let since = self.sent.iter().rfind(|x| knows(x) && self.did[**x].of == did.of && self.did[**x].field == did.field);
            let waits = self.listed(i, did.of).is_some_and(|t| matches!(t.home_wait, Some(HomeWait::Choose { .. })));
            moved || since.is_some_and(|x| (waits || !did.over.contains(x)) && !Self::within(&did.field, &did.value, &self.did[*x].value))
        }

        /// As [`Self::brings`], having `heard` this first: what was done
        /// later and is known there stays later.
        fn brings_after(&mut self, i: usize, heard: &BTreeSet<usize>) {
            self.takes(i);
            let new: Vec<usize> = self.macs[i].log.iter().copied().filter(|d| !self.sent.contains(d)).collect();
            for d in new {
                if self.wide && self.alone.contains(&d) && self.is_not_sent(i, d, heard) {
                    self.macs[i].knows.remove(&d);
                    self.macs[i].log.remove(&d);
                    (self.did[d].mate, self.did[d].of) = (usize::MAX, usize::MAX);
                    continue;
                }
                let later = |x: &usize| *x > d && (self.macs[i].log.contains(x) || heard.contains(x)) && self.did[*x].of == self.did[d].of && self.did[*x].field == self.did[d].field;
                let at = self.sent.iter().position(later).unwrap_or(self.sent.len());
                self.sent.insert(at, d);
            }
        }

        /// What host `from` hands on of what its log holds: central host `c`
        /// all of it, a member what was done on it.
        fn sends(&self, from: usize, c: usize) -> BTreeSet<usize> {
            self.macs[from].log.iter().copied().filter(|d| from == c || self.did[*d].by == from).collect()
        }

        fn takes(&mut self, i: usize) {
            let ws = self.ws();
            let mac = &mut self.macs[i];
            let on = mac.m.team.is_synced(&ws);
            let own = |t: &Teammate| t.routines.iter().any(|r| r.id.starts_with('r'));
            let waits = || mac.m.list_team().iter().any(own) || mac.m.team.unsent().iter().any(|(t, _)| own(t));
            if on || (mac.m.team.is_unsaved() && mac.m.team_sync_enabled(&ws) && !waits()) {
                mac.knows.append(&mut mac.aside);
                mac.log.extend(mac.knows.clone());
            }
            let unsaved = mac.m.team.is_unsaved();
            if on && !unsaved {
                mac.knows = mac.log.clone();
                mac.due.clear();
            }
            let mac = &self.macs[i];
            let off = mac.m.folder_turned_off(&crate::synced_store::TEAM, &ws);
            if unsaved && (off || mac.m.team_sync_enabled(&ws)) {
                self.macs[i].due = self.macs[i].log.clone();
                return;
            }
            if on || unsaved || !(off || !mac.due.is_empty()) {
                return;
            }
            // With team sync off a home takes what was narrowed meanwhile: an
            // access change, a pause nobody took back later, a deleted routine.
            let narrows = |d: &Did| match (d.field.as_str(), d.value.as_str()) {
                (f, _) if Self::is_access(f) => true,
                ("paused", _) => self.last(d.mate, "paused", &mac.log).iter().any(|(_, v)| *v == "true"),
                (field, value) => field.starts_with('R') && value.is_empty(),
            };
            let among = if off { &mac.log } else { &mac.due };
            let taken: Vec<usize> = among.iter().copied().filter(|d| narrows(&self.did[*d])).collect();
            self.macs[i].knows.extend(taken);
        }

        /// The host whose word on access and resumes counts for `mate`, beside
        /// the central host's.
        fn home_of(&self, mate: usize) -> Option<usize> {
            let m = &self.mates[mate];
            m.home.map(|h| h.0).or((!m.asked).then_some(m.hired_on))
        }

        /// Whether host `mac` knows that `mate` had a home from a central host
        /// before this one.
        fn had_home(&self, mac: usize, mate: usize) -> bool {
            self.mates[mate].asked || self.did.iter().enumerate().any(|(i, d)| d.of == mate && d.field == "home" && d.mate != mate && self.macs[mac].log.contains(&i))
        }

        /// Another central host took over: no home from before counts, and no
        /// resume of a teammate that had one.
        fn homes_over(&mut self) {
            let homes: Vec<usize> = (0..self.did.len()).filter(|d| self.did[*d].field == "home").collect();
            for m in &mut self.mates {
                m.asked |= m.has;
                m.resume_over |= m.may_have || m.home.is_some();
            }
            self.over(&homes);
        }

        fn unheard(&mut self) {
            self.macs.iter_mut().for_each(|m| m.heard = false);
        }

        /// At most one host runs each teammate, and only where the user put
        /// it: the host that hired it, or the last home they chose, once
        /// confirmed there at that number. A host away learns of a move only
        /// as it links again, so only those that heard are looked at.
        fn check_where(&self) {
            for (n, mate) in self.mates.iter().enumerate() {
                let runs: Vec<usize> = self.live.iter().copied().filter(|&i| self.macs[i].awake && self.macs[i].heard).filter(|&i| self.listed(i, n).is_some_and(|t| self.macs[i].m.runs_here(&t).is_ok())).collect();
                let names: Vec<&str> = runs.iter().map(|&i| NAMES[i]).collect();
                if runs.len() > 1 {
                    self.fail(format!("T{n} runs on {names:?}"));
                }
                let may = |i: usize| match self.home(n, |d| self.macs[i].log.contains(&d)) {
                    None => i == mate.hired_on && !self.had_home(i, n),
                    // The first home, at the host that hired it, needs no confirm.
                    Some(home) => home.0 == i && (mate.confirmed.contains(&home) || home == (mate.hired_on, 1)),
                };
                if let Some(i) = runs.iter().find(|i| !may(**i)) {
                    self.fail(format!("T{n} runs on {}, where the user did not put it", NAMES[*i]));
                }
            }
        }

        /// All hosts back, every team saved, synced until nothing changes;
        /// then what the hosts show is what the user did last.
        fn settle(&mut self) {
            self.say("settle".into());
            for i in self.live.clone() {
                self.macs[i].awake = true;
                self.macs[i].not_saved = None;
            }
            let lists = |r: &Self| r.live.iter().map(|&i| r.macs[i].m.list_team()).collect::<Vec<_>>();
            for round in 0.. {
                let before = lists(self);
                for i in self.live.clone() {
                    self.macs[i].m.save_team_again();
                    self.macs[i].m.sync_team();
                    self.brings(i);
                    self.arrived(i);
                }
                self.exchange();
                if round > 0 && lists(self) == before {
                    break;
                }
                if round > 9 {
                    self.fail("the hosts never settle".into());
                }
            }
            self.check_where();
            let on = self.on();
            let all: BTreeSet<usize> = (0..self.did.len()).collect();
            for n in 0..self.mates.len() {
                let shows: Vec<(usize, Teammate)> = self.live.iter().filter_map(|&i| Some((i, self.listed(i, n)?))).collect();
                if self.mates[n].let_go {
                    if let Some((i, _)) = shows.first() {
                        self.fail(format!("T{n} was let go and is on {}", NAMES[*i]));
                    }
                    continue;
                }
                let waits = |t: &Teammate| t.home_wait.is_some();
                let runs = shows.iter().any(|(i, t)| self.macs[*i].m.runs_here(t).is_ok());
                if !runs && !shows.iter().any(|(_, t)| waits(t)) {
                    self.fail(format!("NOWHERE T{n} runs nowhere and does not say why, listed on {:?}, on {on}", shows.iter().map(|(i, t)| (NAMES[*i], t.home.clone(), t.home_epoch, t.home_wait.clone())).collect::<Vec<_>>()));
                }
                if let Some((i, t)) = shows.iter().find(|(i, t)| t.home_wait == Some(HomeWait::Confirm) && self.mates[n].confirmed.contains(&(*i, t.home_epoch))) {
                    self.fail(format!("TWICE T{n} asks again on {} for number {}", NAMES[*i], t.home_epoch));
                }
                let asks = shows.iter().filter(|(_, t)| matches!(t.home_wait, Some(HomeWait::Choose { .. }))).count();
                let chosen = self.mates[n].home.is_some();
                if (self.mates[n].asked && !chosen && asks != 3) || (asks > 0 && (chosen || !self.mates[n].may_have)) {
                    self.fail(format!("ASKS T{n} waits for a choice on {asks} hosts, on {on}, of {:?}", shows.iter().map(|(i, t)| (NAMES[*i], t.home.clone(), t.home_epoch, t.home_wait.clone())).collect::<Vec<_>>()));
                }
                if on && shows.len() != 3 {
                    self.fail(format!("T{n} is on {:?} alone, with team sync on", shows.iter().map(|(i, _)| NAMES[*i]).collect::<Vec<_>>()));
                }
                let mut fields: Vec<String> = self.did.iter().filter(|d| d.mate == n).map(|d| d.field.clone()).collect();
                fields.retain(|f| f != "home");
                fields.sort();
                fields.dedup();
                for f in fields {
                    for (i, t) in &shows {
                        let shown = Self::shown(t, &f);
                        let mut last = self.last(n, &f, if on { &all } else { &self.macs[*i].knows });
                        let due = self.last(n, &f, &self.macs[*i].knows.union(&self.macs[*i].due).copied().collect());
                        // One that waits is as the log has it, with the access
                        // it would have on this host.
                        let asks = matches!(t.home_wait, Some(HomeWait::Choose { .. }));
                        // What was changed here alone may have left with an
                        // earlier home: it is sent once team sync is on.
                        let sent = self.last(n, &f, &self.macs[*i].log);
                        let none = shown.is_empty() && (last.is_empty() || (asks && sent.is_empty()));
                        if asks {
                            last.extend(sent);
                            last.extend(self.last(n, &f, &self.macs[*i].log.union(&self.macs[*i].knows).copied().collect()));
                            last.extend(self.did.iter().enumerate().rfind(|(_, d)| Self::is_access(&f) && d.of == n && d.field == f && (d.by == *i || d.by == self.live[0])).map(|(at, d)| (at, d.value.as_str())));
                        }
                        if asks && self.wide && Self::is_access(&f) {
                            let at = *i;
                            let when = |i: usize| (self.sent.iter().position(|s| *s == i).unwrap_or(usize::MAX), i);
                            let heard = |by: &[usize]| self.did.iter().enumerate().filter(|(i, d)| d.of == n && d.field == f && (by.is_empty() || by.contains(&d.by)) && (self.macs[at].log.contains(i) || self.macs[at].knows.contains(i))).max_by_key(|(i, _)| when(*i)).map(|(i, d)| (i, d.value.as_str()));
                            let words = [heard(&[]), heard(&[at, self.live[0]])];
                            if let Some((_, set)) = words.iter().flatten().find(|(_, set)| !Self::within(&f, &shown, set)) {
                                self.fail(format!("WAITS T{n}'s {f} is {shown:?} on {}, and was set {set:?}", NAMES[*i]));
                            }
                            last = words.into_iter().flatten().collect();
                        }
                        if !on && !Self::is_access(&f) && due.iter().any(|(_, v)| *v == shown) {
                            last = due;
                        }
                        // A host with team sync off may have heard more than it
                        // has to show: what was set last is right anywhere.
                        let here = last.clone();
                        if !on && !Self::is_access(&f) {
                            last.extend(self.last(n, &f, &all).into_iter().filter(|(_, v)| *v != "false"));
                        }
                        let within = |set: &str| Self::within(&f, &shown, set);
                        let fits: Vec<usize> = last
                            .iter()
                            .filter(|(_, v)| match f.as_str() {
                                // One that waits for a choice runs nowhere, and
                                // the choice takes the narrower.
                                f if Self::is_access(f) => within(v) || t.home_wait == Some(HomeWait::Claims),
                                // Its home's resume counts once that home is
                                // chosen again under a new central host, and
                                // another host's no more.
                                "paused" => *v == shown || (t.paused && (self.mates[n].resume_over || t.home_wait == Some(HomeWait::Claims))),
                                _ => *v == shown,
                            })
                            .map(|(i, _)| *i)
                            .collect();
                        // Off, the narrower of what this host did alone and
                        // what the log says counts.
                        let as_narrow = |v: &str| if f == "paused" { shown == "true" || v == "false" } else { !Self::is_access(&f) || within(v) || t.home_wait == Some(HomeWait::Claims) };
                        let (logged, alone): (Vec<_>, Vec<_>) = here.iter().partition(|(d, _)| self.macs[*i].log.contains(d));
                        let narrower = on || asks || (alone.iter().all(|(_, v)| as_narrow(v)) && (logged.is_empty() || logged.iter().any(|(_, v)| as_narrow(v))));
                        // One made elsewhere since it was off is not here yet.
                        if !narrower || (fits.is_empty() && !none) {
                            self.fail(format!("T{n}'s {f} is {shown:?} on {}, and the user set {:?} last", NAMES[*i], last.iter().map(|l| l.1).collect::<Vec<_>>()));
                        }
                        // The order is settled now: the others are over.
                        if let Some(d) = fits.last().copied().filter(|_| on && !asks) {
                            let others: Vec<usize> = last.iter().map(|l| l.0).filter(|o| *o != d).collect();
                            self.macs[*i].knows.insert(d);
                            self.did[d].over.extend(others);
                        }
                    }
                }
            }
            if on {
                self.mates.iter_mut().for_each(|m| m.has = true);
                self.macs.iter_mut().for_each(|m| (m.knows, m.log) = (all.clone(), all.clone()));
            }
        }

        fn hire(&mut self, i: usize) {
            let n = self.mates.len();
            let may_have = self.macs[i].m.team.is_synced(&self.ws()) || self.on();
            let Ok(t) = self.macs[i].m.hire_teammate(TeamHire { workspace: self.ws(), name: format!("T{n}"), role: "Reviewer".into(), ..Default::default() }) else { return };
            self.say(format!("hire T{n} on {}", NAMES[i]));
            self.mates.push(Mate { id: t.id, hired_on: i, home: None, confirmed: BTreeSet::new(), let_go: false, may_have, has: false, asked: false, resume_over: false });
            for (f, v) in [("instructions", ""), ("paused", "false"), ("connectors", "")] {
                self.note(i, n, f, v.into());
            }
            for (f, v) in [("chat_mode", "manual"), ("mode", "manual"), ("max_sessions", "4"), ("all_projects", "true")].into_iter().filter(|_| self.wide).collect::<Vec<_>>() {
                self.note(i, n, f, v.into());
            }
        }

        /// One edit of teammate `n` on host `i`; one that is refused changes
        /// nothing.
        fn edit(&mut self, i: usize, n: usize) {
            let Some(t) = self.listed(i, n) else { return };
            // An edit kept on this host alone needs a team it can save.
            if self.macs[i].not_saved.is_some() && !self.macs[i].m.team_sync_enabled(&self.ws()) {
                return;
            }
            self.made += 1;
            let new = format!("v{}", self.made);
            let of = |id: &str| TeamUpdate { id: id.into(), ..Default::default() };
            let modes = ["manual", "acceptEdits", "auto"];
            let odds = ["chat_mode", "mode"].map(|f| if self.did.iter().filter(|d| d.of == n && d.field == f).count() > 1 { 4 } else { 2 });
            let what = match self.below(if self.wide { 11 } else { 7 }) {
                // A mode never set here is set sooner, the more so once another
                // host set it: two that did not hear of each other.
                _ if self.wide && t.chat_mode.is_none() && self.below(odds[0]) != 1 => 7,
                _ if self.wide && t.mode.is_none() && self.below(odds[1]) != 1 => 8,
                what => what,
            };
            let (field, value, req) = match what {
                7 => {
                    let m = modes[self.below(3)];
                    ("chat_mode".to_string(), m.into(), TeamUpdate { chat_mode: Some(m.into()), ..of(&t.id) })
                }
                8 => {
                    let m = modes[self.below(3)];
                    ("mode".to_string(), m.into(), TeamUpdate { mode: Some(m.into()), ..of(&t.id) })
                }
                9 => {
                    let n = self.below(7);
                    ("max_sessions".to_string(), n.to_string(), TeamUpdate { max_sessions: Some(n as u32), ..of(&t.id) })
                }
                10 => ("all_projects".to_string(), (!t.all_projects).to_string(), TeamUpdate { all_projects: Some(!t.all_projects), ..of(&t.id) }),
                0 | 1 => ("instructions".to_string(), new.clone(), TeamUpdate { instructions: Some(new), ..of(&t.id) }),
                2 => ("paused".to_string(), (!t.paused).to_string(), TeamUpdate { paused: Some(!t.paused), ..of(&t.id) }),
                3 => {
                    let fewer: Vec<String> = t.connectors.iter().skip(1).cloned().collect();
                    ("connectors".to_string(), fewer.join(","), TeamUpdate { connectors: Some(fewer), ..of(&t.id) })
                }
                4 => {
                    let mut more = t.connectors.clone();
                    more.push(new);
                    more.sort();
                    ("connectors".to_string(), more.join(","), TeamUpdate { connectors: Some(more), ..of(&t.id) })
                }
                _ if t.routines.is_empty() || (t.routines.len() < 3 && self.below(2) == 0) => {
                    let name = format!("R{}", self.made);
                    (name.clone(), new.clone(), TeamUpdate { routine: Some(moonlet_proto::types::Routine { text: new, ..routine(&name, "9:00") }), ..of(&t.id) })
                }
                k => {
                    let r = t.routines[self.below(t.routines.len())].clone();
                    match k {
                        5 => (r.name.clone(), new.clone(), TeamUpdate { routine: Some(moonlet_proto::types::Routine { text: new, ..r }), ..of(&t.id) }),
                        _ => (r.name.clone(), String::new(), TeamUpdate { delete_routine: Some(r.id), ..of(&t.id) }),
                    }
                }
            };
            // A list that could not be saved is behind the log it writes to.
            let behind = self.macs[i].m.team.is_unsaved() && self.macs[i].m.team_sync_enabled(&self.ws());
            let on_log = self.macs[i].m.team_on_log().teammates.into_iter().find(|l| behind && l.id == t.id);
            let was = match (field.as_str(), on_log) {
                ("connectors", Some(l)) => l.access.connectors.join(","),
                ("paused", Some(l)) => l.paused.to_string(),
                ("chat_mode", Some(l)) => l.access.chat_mode.unwrap_or("manual".into()),
                ("mode", Some(l)) => l.access.mode.unwrap_or("manual".into()),
                ("max_sessions", Some(l)) => l.access.max_sessions.unwrap_or(0).to_string(),
                ("all_projects", Some(l)) => l.access.all_projects.to_string(),
                _ => Self::shown(&t, &field),
            };
            let stamp = |m: &SessionManager| m.team_on_log().teammates.into_iter().find(|l| l.id == t.id).and_then(|l| l.stamps.get(&field).cloned());
            let stamped = stamp(&self.macs[i].m);
            let took = self.macs[i].m.update_teammate(req, Path::new("/opt/moonlet"));
            self.say(format!("T{n}'s {field} = {value:?} on {}{}", NAMES[i], took.as_ref().err().map(|e| format!(": refused, {e}")).unwrap_or_default()));
            // One that sets what is there already is no edit.
            if let Err(e) = &took {
                let why = e.to_string();
                // It may have taken a newer team first, without this one.
                // Its log knows, though its list may be behind.
                let now = self.macs[i].m.team_on_log().teammates.into_iter().find(|l| l.id == t.id);
                let may = i == self.live[0] || now.as_ref().is_some_and(|t| t.home.as_deref() == Some(NAMES[i]));
                let gone = why.starts_with("no teammate") && self.listed(i, n).is_none() || why.contains("no longer there") && now.is_some_and(|t| t.routines.iter().all(|r| r.name != field));
                if !(why.contains("changes its") && !may || why.contains("cannot take the team") || !self.macs[i].m.team.is_synced(&self.ws()) && self.listed(i, n).is_some_and(|t| matches!(t.home_wait, Some(HomeWait::Choose { .. }))) || gone) {
                    self.fail(format!("REFUSED T{n} {field} on {}: {why}", NAMES[i]));
                }
            }
            // One set for the first time, or anew on the log, is an edit,
            // whatever it was.
            let first = self.wide && (field == "chat_mode" && t.chat_mode.is_none() || field == "mode" && t.mode.is_none() || Self::is_access(&field) && stamp(&self.macs[i].m) != stamped);
            if took.is_ok() && (value != was || first) {
                self.note(i, n, &field, value);
                // Nor does a resume count from a home it moved away from.
                let counts = i == self.live[0] || self.home_of(n) == Some(i);
                let resumes = field == "paused" && t.paused;
                if (resumes || self.roams && Self::is_access(&field)) && !counts {
                    self.did.last_mut().unwrap().mate = usize::MAX;
                    // A pause made here alone is taken back with it.
                    let alone: Vec<usize> = self.macs[i].knows.difference(&self.macs[i].log).copied().filter(|d| resumes && self.did[*d].mate == n && self.did[*d].field == "paused").collect();
                    alone.into_iter().for_each(|d| self.did[d].mate = usize::MAX);
                }
                let m = &self.mates[n];
                let given = i == self.live[0] || !m.may_have || m.home.is_some_and(|h| h.0 == i);
                self.mates[n].resume_over &= !(counts && given && self.macs[i].central == self.live[0] && resumes);
            }
        }

        /// What the user did in `did` counts no more, by X127's rules.
        fn over(&mut self, did: &[usize]) {
            did.iter().for_each(|d| self.did[*d].mate = usize::MAX);
            for n in 0..self.mates.len() {
                self.mates[n].home = self.home(n, |_| true);
            }
        }

        fn move_home(&mut self, n: usize) {
            let c = self.live[0];
            let at = self.below(3);
            let to = self.live[at];
            let Some(t) = self.listed(c, n).filter(|_| self.macs[c].awake && self.macs[c].not_saved.is_none()) else { return };
            let behind = self.macs[c].m.team.is_unsaved();
            let had_home = t.home.is_some() && !matches!(t.home_wait, Some(HomeWait::Choose { .. }));
            if had_home && t.home.as_deref() == Some(NAMES[to]) {
                return;
            }
            let Ok(moved) = self.macs[c].m.move_teammate_home(&t.id, NAMES[to], t.home_epoch) else { return };
            // Its home is that host already.
            let number = moved.home_epoch;
            if number == 0 {
                return;
            }
            self.say(format!("move T{n} to {}, number {number}", NAMES[to]));
            let before = |(d, did): (usize, &Did)| (did.of == n && did.field == "home" && self.macs[c].log.contains(&d)).then(|| did.value.split_once(' ').unwrap().1.parse::<u64>().unwrap());
            if self.did.iter().enumerate().filter_map(before).any(|before| number <= before) {
                self.fail("the number does not go up".into());
            }
            // Given to a host again, what it set before counts again.
            for d in self.did.iter_mut().filter(|d| !had_home && d.of == n && Self::is_access(&d.field) && [to, c].contains(&d.by)) {
                d.mate = n;
            }
            // So does what was set last, wherever that was.
            for f in ["connectors", "chat_mode", "mode", "max_sessions", "all_projects"].into_iter().filter(|_| self.wide && !had_home) {
                if let Some(d) = self.did.iter_mut().rfind(|d| d.of == n && d.field == f) {
                    d.mate = n;
                }
            }
            // Each value is written, no wider than that host or the central
            // host set it last, nor than anybody did, as far as it heard.
            let chose = self.wide && matches!(t.home_wait, Some(HomeWait::Choose { .. }));
            for f in ["connectors", "chat_mode", "mode", "max_sessions", "all_projects"].into_iter().filter(|_| chose) {
                let heard = |by: &[usize]| self.did.iter().enumerate().rfind(|(i, d)| d.of == n && d.field == f && (by.is_empty() || by.contains(&d.by)) && self.macs[c].log.contains(i)).map(|(_, d)| d.value.clone());
                let now = Self::shown(&moved, f);
                if let Some(set) = [heard(&[]), heard(&[to, c])].into_iter().flatten().find(|set| !Self::within(f, &now, set)) {
                    self.fail(format!("WIDER T{n}'s {f} is {now:?} as its home is given, and was {set:?}"));
                }
            }
            let first = self.did.len();
            self.note(c, n, "home", format!("{to} {number}"));
            self.mates[n].home = Some((to, number));
            self.mates[n].may_have = true;
            self.mates[n].resume_over |= !had_home;
            // Access goes with a move as the central host has it then, and so
            // does a resume: one its old home made unheard is over. Its list
            // may be behind its log until its team is saved again.
            self.brings(c);
            let heard = self.macs[c].log.clone();
            let of = |d: &Did, f: &str| d.mate == n && d.field == f;
            let resumed: Vec<usize> = (0..first).filter(|i| of(&self.did[*i], "paused") && self.did[*i].value == "false" && !heard.contains(i)).collect();
            // With each, the pause it took back that nobody heard of either.
            // One that is on the log is every member's, and stays.
            let paused = |i: &usize| of(&self.did[*i], "paused") && !heard.contains(i) && !self.macs[self.did[*i].by].log.contains(i) && resumed.iter().any(|r| self.did[*r].over.contains(i));
            let narrowed = |i: &usize| self.did[*i].mate == n && Self::is_access(&self.did[*i].field) && !heard.contains(i);
            let over: Vec<usize> = (0..first).filter(|i| resumed.contains(i) || paused(i) || narrowed(i)).collect();
            over.into_iter().for_each(|i| self.did[i].mate = usize::MAX);
            let t = if behind || chose { moved } else { t };
            if chose {
                for f in ["connectors", "chat_mode", "mode", "max_sessions", "all_projects"] {
                    self.note(c, n, f, Self::shown(&t, f));
                }
            }
            if had_home {
                for f in ["connectors", "chat_mode", "mode", "max_sessions", "all_projects"].into_iter().take(if self.wide { 5 } else { 1 }) {
                    self.note(c, n, f, Self::shown(&t, f));
                }
                self.note(c, n, "paused", t.paused.to_string());
            }
            // The log has it at once, whatever team sync is.
            let dids = first..self.did.len();
            self.sent.extend(dids.clone());
            self.macs[c].log.extend(dids);
            // From here on it follows the log no more, unless team sync is on.
            if self.wide {
                self.arrived(c);
            }
            self.unheard();
        }

        fn confirm(&mut self, i: usize, n: usize) {
            let Some(t) = self.listed(i, n).filter(|t| t.home_wait == Some(HomeWait::Confirm)) else { return };
            let took = confirm(&self.macs[i].m, &t.id, t.home_epoch);
            self.say(format!("confirm T{n} on {}, number {}{}", NAMES[i], t.home_epoch, took.as_ref().err().map(|e| format!(": refused, {e}")).unwrap_or_default()));
            if took.is_ok() {
                self.mates[n].confirmed.insert((i, t.home_epoch));
            }
        }

        fn let_go(&mut self, i: usize, n: usize) {
            if self.listed(i, n).is_none() || self.macs[i].not_saved.is_some() {
                return;
            }
            let took = self.macs[i].m.let_go_teammate(&self.mates[n].id);
            self.say(format!("let T{n} go on {}{}", NAMES[i], took.as_ref().err().map(|e| format!(": refused, {e}")).unwrap_or_default()));
            self.mates[n].let_go |= took.is_ok();
        }

        /// The account gets another central host: a Mac new to it, in place of
        /// the one before, or one of its members. No teammate runs on one
        /// that leaves, and none was let go there that the log still holds:
        /// that word would leave with it.
        async fn change_central(&mut self) {
            let old = self.live[0];
            let never_heard = self.live[1..].iter().copied().find(|&i| self.wide && self.macs[i].central == i);
            if let Some(i) = never_heard.filter(|_| self.below(4) > 0) {
                self.back_to(i);
                return;
            }
            if !self.roams && !self.live.iter().all(|&i| self.macs[i].awake && self.macs[i].not_saved.is_none()) {
                return;
            }
            let lives_there = self.mates.iter().any(|m| m.home.map_or(m.hired_on, |h| h.0) == old && !self.macs[old].m.let_go_on_account(&m.id));
            self.exchange();
            // What only the one that leaves holds would leave with it.
            let others = self.live[1..].to_vec();
            let holds = |i: usize, id: &str| self.macs[i].m.team_on_log().teammates.iter().any(|t| t.id == id) || self.macs[i].m.list_team().iter().any(|t| t.id == id);
            let leaves = |m: &Mate| if m.let_go { !others.iter().any(|&i| self.macs[i].m.let_go_on_account(&m.id)) } else { !others.iter().any(|&i| holds(i, &m.id)) };
            let lives_there = lives_there || (self.roams && self.mates.iter().any(leaves));
            // Nor on one that a central host from before may bring back.
            let lives_there = lives_there || (self.wide && self.did.iter().any(|d| d.field == "home" && d.value.starts_with(&format!("{old} ")) && self.mates.get(d.of).is_some_and(|m| !m.let_go)) || self.mates.iter().any(|m| !m.let_go && m.hired_on == old));
            let new = match self.below(2) {
                0 if !lives_there && self.macs.len() < NAMES.len() => {
                    let new = self.join().await;
                    self.live[0] = new;
                    self.new_host = true;
                    self.macs[new].m.set_central_here(true);
                    self.macs[new].m.referee_permissions(None);
                    self.say(format!("{} joins as the central host, in place of {}", NAMES[new], NAMES[old]));
                    let gone: Vec<usize> = (0..self.did.len()).filter(|d| !others.iter().any(|&i| [&self.macs[i].log, &self.macs[i].knows, &self.macs[i].aside].iter().any(|s| s.contains(d)))).collect();
                    for d in &gone {
                        if self.did[*d].field == "home" && self.did[*d].mate < self.mates.len() {
                            let n = self.did[*d].mate;
                            self.did[*d + 1..].iter_mut().filter(|l| l.of == n && l.field != "home" && l.mate == usize::MAX && l.by != old).for_each(|l| l.mate = n);
                        }
                    }
                    self.over(&gone);
                    gone.iter().for_each(|d| self.did[*d].of = usize::MAX);
                    // A resume the one that leaves made may count no more there.
                    let home = |n: usize| self.mates[n].home.map_or(self.mates[n].hired_on, |h| h.0);
                    let resumed: Vec<usize> = self.did.iter().filter(|d| d.field == "paused" && d.value == "false" && d.mate < self.mates.len() && d.by != home(d.mate)).map(|d| d.mate).collect();
                    resumed.into_iter().for_each(|n| self.mates[n].resume_over = true);
                    new
                }
                _ => {
                    let at = 1 + self.below(2);
                    // One that never heard that another took its place is the
                    // central host still, and takes over nothing.
                    let new = self.live[at];
                    if !self.macs[new].awake || self.macs[new].central == new {
                        return;
                    }
                    self.live.swap(0, at);
                    let new = self.live[0];
                    let before = self.macs[new].central;
                    self.macs[old].counted = Some(self.counted());
                    self.macs[new].m.set_central_here(true);
                    self.macs[new].m.set_central_account(None);
                    self.macs[new].m.referee_permissions(Some(NAMES[before]));
                    self.macs[new].central = new;
                    if self.wide {
                        self.brings(new);
                    }
                    self.say(format!("{} is the central host instead of {}", NAMES[new], NAMES[old]));
                    // Its word on homes, access and resumes that the new one
                    // has not heard of counts no more.
                    let unheard: Vec<usize> = (0..self.did.len())
                        .filter(|d| self.roams && self.did[*d].by == old && self.did[*d].mate < self.mates.len() && !self.macs[new].log.contains(d))
                        .filter(|d| match self.did[*d].field.as_str() {
                            "home" => true,
                            f if Self::is_access(f) => self.mates[self.did[*d].mate].home.map_or(self.mates[self.did[*d].mate].hired_on, |h| h.0) != old,
                            "paused" => self.did[*d].value == "false" && self.mates[self.did[*d].mate].home.map_or(self.mates[self.did[*d].mate].hired_on, |h| h.0) != old,
                            _ => false,
                        })
                        .collect();
                    self.over(&unheard);
                    new
                }
            };
            self.homes_over();
            for i in self.live[1..].to_vec() {
                if self.macs[i].awake {
                    self.link_anew(i);
                }
            }
            let _ = new;
            self.unheard();
            let c = self.live[0];
            self.macs[c].term = self.own_term(c);
        }

        fn counted(&self) -> (Vec<usize>, Vec<Asked>) {
            (self.did.iter().map(|d| d.mate).collect(), self.mates.iter().map(|m| (m.home, m.has, m.asked, m.resume_over)).collect())
        }

        /// The Macs link to host `i` again, back now, which never heard that
        /// another central host took its place. What it gave counts again only
        /// while no host that is here knows that another gave something.
        fn back_to(&mut self, i: usize) {
            let old = self.live[0];
            let at = self.live.iter().position(|l| *l == i).unwrap();
            self.live.swap(0, at);
            self.macs[i].awake = true;
            self.say(format!("back to {}, which never heard, instead of {}", NAMES[i], NAMES[old]));
            let known = self.live.iter().any(|&m| self.macs[m].awake && self.replaced(m, i));
            self.macs[old].counted = Some(self.counted());
            if let Some((mates, asked)) = self.macs[i].counted.take().filter(|_| !known) {
                let since = mates.len();
                // What left with the only Mac that had it stays gone.
                self.did.iter_mut().zip(mates).filter(|(d, _)| d.of != usize::MAX).for_each(|(d, mate)| d.mate = mate);
                self.mates.iter_mut().zip(asked).for_each(|(m, was)| (m.home, m.has, m.asked, m.resume_over) = (was.0, was.1, was.2, was.3 || m.resume_over));
                // What its home, or this host, set meanwhile counts here.
                for d in since..self.did.len() {
                    let (of, by) = (self.did[d].of, self.did[d].by);
                    if of < self.mates.len() && self.did[d].mate == usize::MAX && self.did[d].field != "home" && (by == i || self.home_of(of) == Some(by)) {
                        self.did[d].mate = of;
                    }
                }
            }
            // What the other gave that did not reach it counts no more there.
            let unheard: Vec<usize> = (0..self.did.len()).filter(|d| self.did[*d].by == old && self.did[*d].field == "home" && !self.macs[i].log.contains(d)).collect();
            self.over(&unheard);
            for m in self.live[1..].to_vec() {
                if self.macs[m].awake {
                    self.link_anew(m);
                    self.hears();
                }
            }
            self.unheard();
        }

        /// Host `i` is its own central host for a moment, and links to the
        /// same one again.
        fn alone_for_a_while(&mut self, i: usize) {
            let c = self.live[0];
            if i == c || !self.macs[i].awake || !self.macs[c].awake || self.macs[i].central != c {
                return;
            }
            self.say(format!("{} is its own central host, and links to {} again", NAMES[i], NAMES[c]));
            self.macs[i].m.set_central_here(true);
            self.macs[i].m.set_central_account(None);
            self.macs[i].m.referee_permissions(None);
            // Its own word on team sync from an earlier time counts meanwhile.
            if self.macs[i].m.team.is_synced(&self.ws()) {
                self.mates.iter_mut().for_each(|m| m.may_have = true);
            }
            self.link_anew(i);
            self.hears();
        }

        async fn step(&mut self) {
            if self.on() || self.live.iter().any(|&i| self.macs[i].m.team.is_synced(&self.ws())) {
                self.mates.iter_mut().for_each(|m| m.may_have = true);
            }
            // Two edits of one moment have no order.
            std::thread::sleep(std::time::Duration::from_millis(2));
            let at = self.below(3);
            let i = self.live[at];
            let here: Vec<usize> = (0..self.mates.len()).filter(|n| !self.mates[*n].let_go).collect();
            if here.is_empty() || (here.len() < 2 && self.below(6) == 0) {
                if self.macs[i].not_saved.is_none() {
                    self.hire(i);
                }
                return;
            }
            let n = here[self.below(here.len())];
            match self.below(if self.wide { 25 } else { 20 }) {
                20 => self.alone_for_a_while(i),
                21 | 22 => self.change_central().await,
                // The central host goes, and another takes over without it.
                23 | 24 => {
                    let c = self.live[0];
                    self.macs[c].awake = false;
                    self.say(format!("{} is away", NAMES[c]));
                    self.change_central().await;
                }
                0..=6 => self.edit(i, n),
                7..=9 => {
                    let on = !self.on();
                    let c = self.live[0];
                    if self.macs[c].m.set_team_sync(&self.ws(), on).is_ok() {
                        self.ons.extend(on.then(|| (self.did.len(), self.live[0])));
                        self.brings(c);
                        self.say(format!("team sync {}", if on { "on" } else { "off" }));
                    }
                }
                10 | 11 => self.move_home(n),
                12 | 13 => {
                    for i in self.live.clone() {
                        self.confirm(i, n);
                    }
                }
                14 | 15 => {
                    let back = !self.macs[i].awake;
                    self.macs[i].awake = back;
                    self.say(format!("{} is {}", NAMES[i], if back { "back" } else { "away" }));
                }
                16 => match self.macs[i].not_saved.take() {
                    Some(_) => {
                        self.say(format!("{} can save its team again", NAMES[i]));
                        self.macs[i].m.save_team_again();
                        self.brings(i);
                        self.arrived(i);
                    }
                    None => {
                        self.macs[i].not_saved = Some(not_saved_in(self.macs[i].dir.path()));
                        self.say(format!("{} cannot save its team", NAMES[i]));
                    }
                },
                17 => self.change_central().await,
                18 if self.below(3) == 0 => self.let_go(i, n),
                _ => self.settle(),
            }
        }
    }

    /// Runs `seed`: 40 things the user does, looked at after each one and
    /// each time all three hosts are back. What went wrong, if anything did.
    fn random(seed: u64, roams: bool, wide: bool) -> std::result::Result<(), String> {
        let run = || {
            crate::paths::UNFLUSHED.set(true);
            let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
            runtime.block_on(async {
                let mut r = Random::new(seed, roams, wide).await;
                for _ in 0..if wide { 60 } else { 40 } {
                    r.step().await;
                    if r.new_host && std::env::var("TEAM_NEW_HOST").is_err() {
                        return;
                    }
                    r.exchange();
                    r.check_where();
                }
                r.settle();
            });
        };
        std::panic::catch_unwind(run).map_err(|e| e.downcast_ref::<String>().filter(|why| why.starts_with("seed ")).cloned().unwrap_or_else(|| format!("seed {seed}: the test itself failed, {:?}", e.downcast_ref::<String>())))
    }

    /// X127: whatever the user does on three hosts, in whatever order, with
    /// hosts away, teams that cannot be saved and another central host: a
    /// teammate runs on one host at most and only where the user put it, one
    /// let go is gone, its access is never wider than they set last, and its
    /// instructions, pause and routines are the last ones they set. A failure
    /// prints the seed and the steps. The seeds are those that failed once,
    /// with a fix of X127's missing; `TEAM_SEEDS=<from>..<to>` runs others,
    /// with `TEAM_ROAMS=1` those with hosts away as the central host changes,
    /// with `TEAM_WIDE=1` also those that go back to one that never heard,
    /// `TEAM_THREADS` at a time, else one for each core. A seed ends where a
    /// host new to the account becomes the central host, but with
    /// `TEAM_NEW_HOST=1`.
    #[test]
    fn whatever_the_user_does_the_team_is_what_they_did_last() {
        let wide = std::env::var("TEAM_WIDE").is_ok();
        let roams = wide || std::env::var("TEAM_ROAMS").is_ok();
        let given = std::env::var("TEAM_SEEDS").ok().filter(|s| !s.is_empty());
        let seeds: Vec<(u64, bool, bool)> = match given.as_deref().and_then(|s| s.split_once("..")) {
            Some((from, to)) => (from.parse().unwrap()..to.parse().unwrap()).map(|seed| (seed, roams, wide)).collect(),
            None => FAILED_ONCE.map(|s| (s, false, false)).into_iter().chain(FAILED_ROAMING.map(|s| (s, true, false))).chain(FAILED_WIDE.map(|s| (s, true, true))).collect(),
        };
        let threads = std::env::var("TEAM_THREADS").map_or_else(|_| std::thread::available_parallelism().map_or(8, |n| n.get()), |n| n.parse().unwrap());
        let next = std::sync::atomic::AtomicUsize::new(0);
        let failed = std::sync::Mutex::new(Vec::new());
        std::thread::scope(|s| {
            for _ in 0..threads {
                s.spawn(|| {
                    while let Some((seed, roams, wide)) = seeds.get(next.fetch_add(1, std::sync::atomic::Ordering::SeqCst)) {
                        if let Err(why) = random(*seed, *roams, *wide) {
                            failed.lock().unwrap().push(why);
                        }
                    }
                });
            }
        });
        let failed = failed.into_inner().unwrap();
        assert!(failed.is_empty(), "{} of {} seeds failed:\n{}", failed.len(), seeds.len(), failed.join("\n"));
    }
}
