//! Session designs on every member (X128). Each session design has an
//! account record of kind `design` with `kind = "session"`, and no owner of
//! its own: the member that runs its session publishes it, as X71's owner
//! does, and every other member keeps a read-only copy under
//! `~/.moonlet/design/.copies/sessions/<session id>/`. When the session
//! moves, the member it moved to puts its copy in the session's own place.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use moonlet_core::design::place::DesignAt;
use moonlet_core::design::session::{Shelf, session_place};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{DesignCopies, Local, Round};

/// Where a session design is kept on its session's member (X101).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Store {
    /// `~/.moonlet/design/.sessions/<session id>/`.
    Moonlet,
    /// The worktree's design folder.
    Project,
}

impl Store {
    pub fn as_str(self) -> &'static str {
        match self {
            Store::Moonlet => "moonlet",
            Store::Project => "project",
        }
    }
}

/// A session design's account record, as read from its fields.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rec {
    pub workspace: String,
    pub session: String,
    pub slug: String,
    pub name: String,
    pub store: Store,
    /// The latest snapshot its session's member published.
    pub tree: Option<String>,
}

impl Rec {
    /// A session design's record from its fields; none for a design system
    /// or a workspace design (X71), or while a field it needs is missing.
    pub fn parse(fields: &BTreeMap<String, Value>) -> Option<Rec> {
        let text = |f: &str| fields.get(f).and_then(Value::as_str).map(String::from);
        if text("kind")? != "session" {
            return None;
        }
        let store = match text("store").as_deref() {
            Some("moonlet") => Store::Moonlet,
            _ => Store::Project,
        };
        Some(Rec {
            workspace: text("workspace").unwrap_or_default(),
            session: text("session")?,
            slug: text("slug")?,
            name: text("name").unwrap_or_default(),
            store,
            tree: text("tree"),
        })
    }
}

/// What this member keeps of a session design, by its record's id, in
/// `~/.moonlet/design/.store/session-copies.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Kept {
    pub session: String,
    pub slug: String,
    /// The tree its folders hold: the one applied, or published.
    #[serde(default)]
    pub tree: Option<String>,
    /// Whether this member runs its session and publishes it.
    #[serde(default)]
    pub owned: bool,
}

/// Who runs a session, as this member knows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Runs {
    /// This member, and it has not ended.
    Here,
    /// Another member, by its worker id.
    Elsewhere(String),
    /// It was archived or deleted.
    Ended,
    /// Nothing says yet: a session on its way here, or one the account has
    /// not heard of.
    Unknown,
}

/// One thing to do to bring this member's session designs and the records
/// together.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// A design of a session that runs here with no record: one is made.
    Claim { session: String, slug: String, store: Store },
    /// A design of a session that runs here: snapshot it, and publish the
    /// tree when it changed.
    Publish { id: String },
    /// A design this member published whose folder is gone: removed.
    Unpublish { id: String },
    /// A design of a session that moved here, only a copy here so far: the
    /// copy goes in the session's own place.
    Install { id: String, tree: String },
    /// A design this member published whose session runs elsewhere now.
    Lost { id: String },
    /// Another member's session design: this member's copy takes `tree`.
    Copy { id: String, tree: String },
    /// A design whose record is gone, or whose session ended: its copy goes,
    /// and with `unrecord` its record too.
    Drop { id: String, unrecord: bool },
}

/// What to do, given the account's session design records (by id), what
/// this member keeps (by id), the designs of the sessions it runs (by
/// session and slug, with where each is kept) and who runs each session.
pub fn plan(
    records: &BTreeMap<String, Rec>,
    kept: &BTreeMap<String, Kept>,
    mine: &BTreeMap<(String, String), Store>,
    runs: impl Fn(&str) -> Runs,
) -> Vec<Step> {
    let mut steps = Vec::new();
    // Each design's records: the lowest id is its record, as on every
    // member; another one for the same design is left alone.
    let mut first: BTreeMap<(&str, &str), &String> = BTreeMap::new();
    for (id, r) in records {
        first.entry((r.session.as_str(), r.slug.as_str())).or_insert(id);
    }
    for ((session, slug), store) in mine {
        if !first.contains_key(&(session.as_str(), slug.as_str())) && runs(session) == Runs::Here {
            steps.push(Step::Claim { session: session.clone(), slug: slug.clone(), store: *store });
        }
    }
    for (id, r) in records {
        if first.get(&(r.session.as_str(), r.slug.as_str())) != Some(&id) {
            // A second record this member made for one design: it goes.
            if kept.get(id).is_some_and(|l| l.owned) && runs(&r.session) == Runs::Here {
                steps.push(Step::Unpublish { id: id.clone() });
            }
            continue;
        }
        let local = kept.get(id);
        let owned = local.is_some_and(|l| l.owned);
        let here = mine.contains_key(&(r.session.clone(), r.slug.clone()));
        match runs(&r.session) {
            Runs::Here if here => steps.push(Step::Publish { id: id.clone() }),
            Runs::Here if owned => steps.push(Step::Unpublish { id: id.clone() }),
            // Only a copy this member held while the session ran elsewhere
            // becomes its own: a record alone never writes into a session
            // that runs here.
            Runs::Here => {
                if let Some(tree) = r.tree.as_ref().filter(|_| local.is_some_and(|l| !l.owned && l.tree.is_some())) {
                    steps.push(Step::Install { id: id.clone(), tree: tree.clone() });
                }
            }
            Runs::Elsewhere(_) if owned => steps.push(Step::Lost { id: id.clone() }),
            Runs::Elsewhere(_) => {
                if let Some(tree) = r.tree.as_ref().filter(|t| local.and_then(|l| l.tree.as_ref()) != Some(*t)) {
                    steps.push(Step::Copy { id: id.clone(), tree: tree.clone() });
                }
            }
            Runs::Ended => steps.push(Step::Drop { id: id.clone(), unrecord: true }),
            Runs::Unknown => {}
        }
    }
    for id in kept.keys().filter(|id| !records.contains_key(*id)) {
        steps.push(Step::Drop { id: id.clone(), unrecord: false });
    }
    steps
}

/// A session design of a session this member runs, as found on disk.
struct Found {
    at: DesignAt,
    store: Store,
    workspace: String,
}

impl DesignCopies {
    fn session_copies_file(&self) -> PathBuf {
        self.home.join("design").join(".store").join("session-copies.json")
    }

    fn load_sessions(&self) -> Result<BTreeMap<String, Kept>> {
        let path = self.session_copies_file();
        match std::fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes).with_context(|| format!("cannot read {}", path.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(BTreeMap::new()),
            Err(e) => Err(anyhow::Error::from(e).context(format!("cannot read {}", path.display()))),
        }
    }

    fn save_sessions(&self, kept: &BTreeMap<String, Kept>) -> Result<()> {
        // This user's alone to read, as copies.json.
        crate::mobile::write_private(&self.session_copies_file(), &serde_json::to_vec_pretty(kept)?)
    }

    /// The account's session design records, by id.
    pub fn session_records(&self) -> BTreeMap<String, Rec> {
        self.sessions
            .design_records()
            .iter()
            .filter_map(|(id, fields)| Some((id.clone(), Rec::parse(fields)?)))
            .collect()
    }

    /// Notes that session `session`'s designs changed, so the next round
    /// snapshots them.
    pub fn session_changed(&self, session: &str) {
        self.session_dirty.lock().unwrap().insert(session.to_string());
    }

    /// Who runs session `id`, as this member knows it: its own state for a
    /// session here, else the account's record.
    /// A session still here that the account says another member owns is
    /// on its way out, and one whose designs could not be read (`unread`)
    /// may hold any: neither publishes nor unpublishes.
    fn runs(&self, me: &str, ended: &BTreeSet<String>, unread: &BTreeSet<String>, id: &str) -> Runs {
        let owner = self.sessions.session_record(id).and_then(|r| r.get("owner").and_then(Value::as_str).map(String::from));
        if let Ok(s) = self.sessions.session(id) {
            return match owner {
                _ if s.archived => Runs::Ended,
                Some(o) if o != me => Runs::Unknown,
                _ if unread.contains(id) => Runs::Unknown,
                _ => Runs::Here,
            };
        }
        if ended.contains(id) {
            return Runs::Ended;
        }
        match owner {
            Some(owner) if owner != me => Runs::Elsewhere(owner),
            _ => Runs::Unknown,
        }
    }

    /// The designs of the sessions this member runs, by session and slug,
    /// and the sessions whose designs could not be listed.
    fn found(&self) -> (BTreeMap<(String, String), Found>, BTreeSet<String>) {
        let mut out = BTreeMap::new();
        let mut unread = BTreeSet::new();
        for s in self.sessions.list_sessions().into_iter().filter(|s| !s.archived) {
            let config = moonlet_core::session::read_config(Path::new(&s.path));
            let shelves = moonlet_core::design::session::design_folder(&config).map(|folder| self.store.session_shelves(&s.id, Path::new(&s.path), &folder));
            let Ok(ats) = shelves.and_then(|shelves| self.store.session_design_ats_on(&s.id, &shelves)) else {
                unread.insert(s.id.clone());
                continue;
            };
            let own = self.store.session_dir(&s.id).ok();
            for at in ats {
                let store = if Some(&at.root) == own.as_ref() { Store::Moonlet } else { Store::Project };
                let workspace = s.workspace_id.clone().unwrap_or_default();
                out.insert((s.id.clone(), at.slug.clone()), Found { at, store, workspace });
            }
        }
        (out, unread)
    }

    /// Where this member's copy of a session design is.
    fn copy_at(&self, session: &str, slug: &str) -> Result<DesignAt> {
        Ok(session_place(session, &self.store.copy_shelf(session)?, slug))
    }

    /// The place a session that runs here keeps design `r` in: its own
    /// folder, made when missing, when its project here keeps its session
    /// designs in moonlet (X101), else its worktree's design folder. This
    /// member's project decides, never the record.
    fn own_at(&self, r: &Rec) -> Result<DesignAt> {
        let s = self.sessions.session(&r.session)?;
        let in_moonlet = self
            .sessions
            .list_projects()
            .into_iter()
            .find(|p| p.id == s.project_id)
            .is_some_and(|p| moonlet_core::design::session::keeps_in_moonlet(&moonlet_core::session::read_config(Path::new(&p.path))));
        let store = if in_moonlet { Store::Moonlet } else { Store::Project };
        let shelf = match store {
            Store::Moonlet => {
                let dir = self.store.make_session_dir(&r.session, s.workspace_id.as_deref().unwrap_or(&r.workspace))?;
                Shelf { root: dir, folder: moonlet_core::design::session::MOONLET_FOLDER.to_string() }
            }
            Store::Project => {
                let config = moonlet_core::session::read_config(Path::new(&s.path));
                Shelf { root: PathBuf::from(&s.path), folder: moonlet_core::design::session::design_folder(&config)? }
            }
        };
        Ok(session_place(&r.session, &shelf, &r.slug))
    }

    /// One round of session designs (X128), after the design systems' and
    /// workspace designs' (`items` is what this member keeps of those).
    pub(super) async fn session_round(&self, round: &mut Round<'_>, items: &BTreeMap<String, Local>) -> Result<()> {
        let me = round.me.to_string();
        let records = self.session_records();
        let mut kept = self.load_sessions()?;
        let (found, unread) = self.found();
        let mine: BTreeMap<(String, String), Store> = found.iter().map(|(k, f)| (k.clone(), f.store)).collect();
        let ended = self.sessions.ended_sessions();
        let dirty = std::mem::take(&mut *self.session_dirty.lock().unwrap());
        for step in plan(&records, &kept, &mine, |id| self.runs(&me, &ended, &unread, id)) {
            let done = self.session_step(round, &step, &records, &found, &dirty, items, &mut kept).await;
            if let Err(e) = done {
                tracing::warn!(?step, "session design copies: {e:#}");
                // Its changes are read again next round.
                if let Some(s) = step_session(&step, &records) {
                    self.session_dirty.lock().unwrap().insert(s);
                }
            }
            self.save_sessions(&kept)?;
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    async fn session_step(
        &self,
        round: &mut Round<'_>,
        step: &Step,
        records: &BTreeMap<String, Rec>,
        found: &BTreeMap<(String, String), Found>,
        dirty: &BTreeSet<String>,
        items: &BTreeMap<String, Local>,
        kept: &mut BTreeMap<String, Kept>,
    ) -> Result<()> {
        match step {
            Step::Claim { session, slug, store } => {
                let f = found.get(&(session.clone(), slug.clone())).context("the design went away")?;
                let id = format!("d-{}", uuid::Uuid::new_v4().simple());
                let name = self.store.design_config(&f.at).map(|c| c.name).unwrap_or_default();
                self.sessions.set_design(
                    &id,
                    &[
                        ("kind", json!("session")),
                        ("workspace", json!(f.workspace)),
                        ("session", json!(session)),
                        ("slug", json!(slug)),
                        ("name", json!(name)),
                        ("store", json!(store.as_str())),
                    ],
                );
                kept.insert(id.clone(), Kept { session: session.clone(), slug: slug.clone(), tree: None, owned: true });
                self.publish_session(round, &id, f, None, None, dirty, items, kept).await
            }
            Step::Publish { id } => {
                let r = records.get(id).context("no record")?;
                let f = found.get(&(r.session.clone(), r.slug.clone())).context("the design went away")?;
                self.publish_session(round, id, f, r.tree.clone(), Some(r), dirty, items, kept).await
            }
            Step::Unpublish { id } => {
                self.sessions.delete_design(id);
                kept.remove(id);
                Ok(())
            }
            Step::Install { id, tree } => {
                let r = records.get(id).context("no record")?;
                self.fetch(tree, items).await?;
                let at = self.own_at(r)?;
                // One its agent made meanwhile stays: the next round
                // publishes it, the copy's tree going to the leftovers.
                if at.folder().exists() {
                    return Ok(());
                }
                self.replicas.apply_session(&at, tree).await?;
                self.remove_session_copy(&r.session, &r.slug).await?;
                kept.insert(id.clone(), Kept { session: r.session.clone(), slug: r.slug.clone(), tree: Some(tree.clone()), owned: true });
                tracing::info!(session = r.session, slug = r.slug, "a session design that moved here is its session's own");
                Ok(())
            }
            Step::Lost { id } => {
                let r = records.get(id).context("no record")?;
                let l = kept.get(id).cloned().context("not kept")?;
                // Kept in moonlet, it is this member's to clear: what changed
                // since it was last published goes to the leftovers first.
                // One in the worktree stays, as the worktree's copy does (X72).
                if r.store == Store::Moonlet
                    && let Ok(dir) = self.store.session_dir(&r.session)
                {
                    let shelf = Shelf { root: dir, folder: moonlet_core::design::session::MOONLET_FOLDER.to_string() };
                    let at = session_place(&r.session, &shelf, &r.slug);
                    if at.folder().is_dir() {
                        let now = self.replicas.snapshot_session(&at).await?;
                        if Some(&now) != l.tree.as_ref() {
                            self.session_leftovers(r, &now).await?;
                        }
                        remove_both(&at).await?;
                    }
                }
                kept.insert(id.clone(), Kept { tree: None, owned: false, ..l });
                Ok(())
            }
            Step::Copy { id, tree } => {
                let r = records.get(id).context("no record")?;
                self.fetch(tree, items).await?;
                let at = session_place(&r.session, &self.store.make_copy_shelf(&r.session)?, &r.slug);
                // Recorded before its folder is written, its tree once the
                // folder holds it (SAN-13 P9): a stop meanwhile copies it again.
                kept.insert(id.clone(), Kept { session: r.session.clone(), slug: r.slug.clone(), tree: None, owned: false });
                self.save_sessions(kept)?;
                self.replicas.apply_session(&at, tree).await?;
                if let Some(k) = kept.get_mut(id) {
                    k.tree = Some(tree.clone());
                }
                Ok(())
            }
            Step::Drop { id, unrecord } => {
                if *unrecord {
                    self.sessions.delete_design(id);
                }
                if let Some(l) = kept.get(id).filter(|l| !l.owned) {
                    self.remove_session_copy(&l.session, &l.slug).await?;
                }
                kept.remove(id);
                Ok(())
            }
        }
    }

    /// Publishes a design of a session that runs here when its tree
    /// changed, as X71's owner does. The first time after its session moved
    /// here with the design already in place, a newer tree its former member
    /// published goes to the leftovers, so nothing of either is lost.
    #[allow(clippy::too_many_arguments)]
    async fn publish_session(
        &self,
        round: &mut Round<'_>,
        id: &str,
        f: &Found,
        published: Option<String>,
        rec: Option<&Rec>,
        dirty: &BTreeSet<String>,
        items: &BTreeMap<String, Local>,
        kept: &mut BTreeMap<String, Kept>,
    ) -> Result<()> {
        let local = kept.get(id).cloned();
        let had = local.as_ref().filter(|l| l.owned).and_then(|l| l.tree.clone());
        let session = match &f.at.place {
            moonlet_core::design::place::Place::Session(s) => s.clone(),
            _ => String::new(),
        };
        let read = round.full || had.is_none() || had != published || dirty.contains(&session);
        let tree = match (read, had.clone()) {
            (false, Some(t)) => t,
            _ => self.replicas.snapshot_session(&f.at).await?,
        };
        if local.as_ref().is_none_or(|l| !l.owned)
            && let (Some(r), Some(late)) = (rec, published.as_ref().filter(|t| **t != tree))
            && self.fetch(late, items).await.is_ok()
        {
            self.session_leftovers(r, late).await?;
        }
        let changed = published.as_deref() != Some(tree.as_str());
        if (changed || round.reoffer) && self.link.central_name().is_some() {
            let have: Vec<String> = if round.reoffer { Vec::new() } else { published.into_iter().collect() };
            if let Err(e) = self.offer(&tree, &have).await {
                if have.is_empty() {
                    round.offered = false;
                    return Err(e);
                }
                self.offer(&tree, &[]).await?;
            }
        }
        if changed {
            let name = self.store.design_config(&f.at).map(|c| c.name).unwrap_or_default();
            self.sessions.set_design(id, &[("tree", json!(tree)), ("name", json!(name))]);
        }
        // A copy held from before its session moved here is no longer needed.
        if local.as_ref().is_some_and(|l| !l.owned) {
            self.remove_session_copy(&session, &f.at.slug).await?;
        }
        let (session, slug) = local.map(|l| (l.session, l.slug)).unwrap_or((session, f.at.slug.clone()));
        kept.insert(id.to_string(), Kept { session, slug, tree: Some(tree), owned: true });
        Ok(())
    }

    /// The sessions this member holds copies of the designs of, each with
    /// its workspace and who runs it: that member's worker id and name
    /// (X128). The account's records decide, so a session that moved here
    /// is no longer among them.
    pub fn session_copy_owners(&self) -> BTreeMap<String, (String, String, String)> {
        let me = self.link.info().worker.id;
        let (Ok(kept), records, names) = (self.load_sessions(), self.session_records(), self.sessions.member_names()) else {
            return BTreeMap::new();
        };
        let ended = self.sessions.ended_sessions();
        let mut out = BTreeMap::new();
        for (id, _) in kept.iter().filter(|(_, l)| !l.owned && l.tree.is_some()) {
            let Some(r) = records.get(id) else { continue };
            if let Runs::Elsewhere(owner) = self.runs(&me, &ended, &BTreeSet::new(), &r.session) {
                let name = names.get(&owner).cloned().unwrap_or_else(|| owner.clone());
                out.insert(r.session.clone(), (r.workspace.clone(), owner, name));
            }
        }
        out
    }

    /// Removes this member's copy of a session design, and the copies
    /// folder of its session once it holds none.
    async fn remove_session_copy(&self, session: &str, slug: &str) -> Result<()> {
        let at = self.copy_at(session, slug)?;
        remove_both(&at).await?;
        let root = at.root.clone();
        let designs = root.join(moonlet_core::design::session::MOONLET_FOLDER);
        let empty = std::fs::read_dir(&designs).map_or(true, |mut d| d.next().is_none());
        if empty {
            let _ = std::fs::remove_dir_all(&root);
        }
        Ok(())
    }

    /// Writes tree `tree` of session design `r` to
    /// `$MOONLET_HOME/sync-leftovers/design-session-<session>-<slug>-<time>/`
    /// (X60's leftovers folder): its files, and its comments and history in
    /// `side/`.
    async fn session_leftovers(&self, r: &Rec, tree: &str) -> Result<()> {
        let files = self.replicas.files(tree).await?;
        let root = self.home.join("sync-leftovers");
        let name = format!("design-session-{}-{}", r.session, r.slug);
        tokio::task::spawn_blocking(move || -> Result<()> {
            super::write_leftovers(&root, &name, &files)
        })
        .await??;
        tracing::info!(session = r.session, slug = r.slug, "kept a session design's changes in sync-leftovers");
        Ok(())
    }
}

/// Removes a session design's folder and its comments and history folder.
async fn remove_both(at: &DesignAt) -> Result<()> {
    let at = at.clone();
    tokio::task::spawn_blocking(move || -> Result<()> {
        for rel in [&at.dir, &at.side] {
            let path = at.root.join(rel);
            if std::fs::symlink_metadata(&path).is_ok_and(|m| m.is_dir()) {
                std::fs::remove_dir_all(&path)?;
            }
        }
        Ok(())
    })
    .await?
}

/// The session a step is about.
fn step_session(step: &Step, records: &BTreeMap<String, Rec>) -> Option<String> {
    match step {
        Step::Claim { session, .. } => Some(session.clone()),
        Step::Publish { id } | Step::Unpublish { id } | Step::Install { id, .. } | Step::Lost { id } | Step::Copy { id, .. } | Step::Drop { id, .. } => {
            records.get(id).map(|r| r.session.clone())
        }
    }
}

/// Why a session design cannot be changed here, and the way out: its
/// session runs on member `worker`, named `name`; or, with `worker` empty,
/// the session is not here and which member runs it cannot be told, as
/// while this member's notes of its copies cannot be read, or for a
/// session of this Mac's that was deleted, until the next copy round
/// removes its designs.
pub fn session_copy_refusal(worker: &str, name: &str) -> String {
    if worker.is_empty() {
        "this design's session is not on this Mac and which member runs it cannot be told here: if the session was deleted here, wait, as its designs go at the next copy round; otherwise, to change it, move the session here from the member that runs it".into()
    } else {
        format!("this design is a copy from {name}: its session runs there; to change it here, move the session here")
    }
}

#[cfg(test)]
mod tests {
    // SAN-17: a refusal names who runs the session, when it can be told,
    // and how to change the design.
    #[test]
    fn a_session_design_refused_here_says_the_way_out() {
        assert_eq!(
            super::session_copy_refusal("3c9a5e71", "studio-mini"),
            "this design is a copy from studio-mini: its session runs there; to change it here, move the session here"
        );
        assert_eq!(
            super::session_copy_refusal("", "another member"),
            "this design's session is not on this Mac and which member runs it cannot be told here: if the session was deleted here, wait, as its designs go at the next copy round; otherwise, to change it, move the session here from the member that runs it"
        );
    }

    use super::*;

    fn rec(session: &str, slug: &str, tree: Option<&str>) -> Rec {
        Rec {
            workspace: "w-moonlet".into(),
            session: session.into(),
            slug: slug.into(),
            name: "Team".into(),
            store: Store::Moonlet,
            tree: tree.map(String::from),
        }
    }

    fn kept(session: &str, slug: &str, tree: Option<&str>, owned: bool) -> Kept {
        Kept { session: session.into(), slug: slug.into(), tree: tree.map(String::from), owned }
    }

    /// The MacBook runs `s-labels`; `studio-mini` runs `s-ipad`.
    fn runs(s: &str) -> Runs {
        match s {
            "s-labels" => Runs::Here,
            "s-ipad" => Runs::Elsewhere("w-mini".into()),
            _ => Runs::Unknown,
        }
    }

    #[test]
    fn a_design_of_a_session_run_here_is_claimed_and_published_and_another_members_is_copied() {
        let records = BTreeMap::from([
            ("d-1".to_string(), rec("s-labels", "team", Some("t1"))),
            ("d-2".to_string(), rec("s-ipad", "ipad", Some("t2"))),
        ]);
        let kept = BTreeMap::from([("d-1".to_string(), kept("s-labels", "team", Some("t1"), true))]);
        let mine = BTreeMap::from([
            (("s-labels".to_string(), "team".to_string()), Store::Moonlet),
            (("s-labels".to_string(), "phone".to_string()), Store::Project),
        ]);
        assert_eq!(
            plan(&records, &kept, &mine, runs),
            [
                Step::Claim { session: "s-labels".into(), slug: "phone".into(), store: Store::Project },
                Step::Publish { id: "d-1".into() },
                Step::Copy { id: "d-2".into(), tree: "t2".into() },
            ]
        );
    }

    #[test]
    fn a_session_that_moved_here_takes_its_copies_and_the_member_it_left_loses_them() {
        let records = BTreeMap::from([
            ("d-1".to_string(), rec("s-labels", "team", Some("t1"))),
            ("d-2".to_string(), rec("s-ipad", "ipad", Some("t2"))),
        ]);
        // `s-labels` moved here, a copy here so far; `s-ipad` moved away.
        let kept = BTreeMap::from([
            ("d-1".to_string(), kept("s-labels", "team", Some("t1"), false)),
            ("d-2".to_string(), kept("s-ipad", "ipad", Some("t2"), true)),
        ]);
        assert_eq!(
            plan(&records, &kept, &BTreeMap::new(), runs),
            [Step::Install { id: "d-1".into(), tree: "t1".into() }, Step::Lost { id: "d-2".into() }]
        );
        // A record for a session that runs here, never copied here, writes
        // nothing into it.
        let stranger = BTreeMap::from([("d-5".to_string(), rec("s-labels", "planted", Some("t5")))]);
        assert_eq!(plan(&stranger, &BTreeMap::new(), &BTreeMap::new(), runs), []);
    }

    #[test]
    fn a_design_removed_here_is_unpublished_and_an_ended_sessions_designs_go_with_their_records() {
        let records = BTreeMap::from([
            ("d-1".to_string(), rec("s-labels", "team", Some("t1"))),
            ("d-3".to_string(), rec("s-archived", "old", Some("t3"))),
        ]);
        let kept = BTreeMap::from([
            ("d-1".to_string(), kept("s-labels", "team", Some("t1"), true)),
            ("d-3".to_string(), kept("s-archived", "old", Some("t3"), false)),
            ("d-9".to_string(), kept("s-ipad", "gone", Some("t9"), false)),
        ]);
        let runs = |s: &str| if s == "s-archived" { Runs::Ended } else { runs(s) };
        assert_eq!(
            plan(&records, &kept, &BTreeMap::new(), runs),
            [
                Step::Unpublish { id: "d-1".into() },
                Step::Drop { id: "d-3".into(), unrecord: true },
                Step::Drop { id: "d-9".into(), unrecord: false },
            ]
        );
    }

    #[test]
    fn a_session_whose_designs_cannot_be_read_unpublishes_nothing_and_a_second_record_of_mine_goes() {
        let records = BTreeMap::from([
            ("d-1".to_string(), rec("s-labels", "team", Some("t1"))),
            ("d-2".to_string(), rec("s-labels", "team", Some("t2"))),
            ("d-3".to_string(), rec("s-unread", "old", Some("t3"))),
        ]);
        let kept = BTreeMap::from([
            ("d-1".to_string(), kept("s-labels", "team", Some("t1"), true)),
            ("d-2".to_string(), kept("s-labels", "team", Some("t2"), true)),
            ("d-3".to_string(), kept("s-unread", "old", Some("t3"), true)),
        ]);
        let mine = BTreeMap::from([(("s-labels".to_string(), "team".to_string()), Store::Moonlet)]);
        // `s-unread` runs here, but its designs could not be listed.
        let runs = |s: &str| if s == "s-unread" { Runs::Unknown } else { runs(s) };
        assert_eq!(plan(&records, &kept, &mine, runs), [Step::Publish { id: "d-1".into() }, Step::Unpublish { id: "d-2".into() }]);
    }
}
