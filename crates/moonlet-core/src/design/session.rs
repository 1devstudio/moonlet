//! Session designs (X65): a design made inside a session, which the
//! session's own agent writes. Its `design.toml`, `pages/`, `assets/` and a
//! pinned copy of its design system's styles in `system/` live in the
//! worktree under the project's design folder (`docs/design/<slug>/` unless
//! `.moonlet/config.toml` sets `[design] dir`), and are committed. Its
//! comments, history, built screenshots and a full copy of the design system
//! for the agent to read live in `<worktree>/.moonlet/design/<slug>/`, which
//! a `.gitignore` of `*` keeps out of git.

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::{Context, Result, bail};
use moonlet_proto::methods::{CardChange, DesignCardChange, DesignSystemUpdated};
use moonlet_proto::types::{DesignInfo, DesignKind};

use super::designs::{DESIGN_FILE, DesignConfig, NoSystem};
use super::fsx;
use super::place::{DesignAt, Place};
use super::store::Store;

/// A design built in a session whose worktree has a folder of its slug
/// already, such as one merged into the base branch.
#[derive(Debug, thiserror::Error)]
#[error("{0} is in the worktree already: rename the design before building it")]
pub struct DesignTaken(pub String);

/// Where a project's session designs live when its config names no folder.
pub const DEFAULT_DIR: &str = "docs/design";

/// The folder in a worktree that holds every session design's comments,
/// history and copy of its design system, which git ignores.
pub const SIDE_DIR: &str = ".moonlet/design";

/// A session design's copies of its design system: `system/` beside its
/// pages and in its folder under [`SIDE_DIR`].
const SYSTEM_DIR: &str = "system";

/// The folder of `~/.moonlet/design/` holding each session's own folder,
/// `<session id>/`, for the designs its project keeps in moonlet (X101),
/// and beside each one `<session id>.toml`, the workspace it belongs to.
pub const SESSIONS_DIR: &str = ".sessions";

/// The folder of this member's copies of other members' session designs
/// (X128), beside [`SESSIONS_DIR`].
pub const COPIES_DIR: &str = ".copies";

/// The design folder in a session's own folder under [`SESSIONS_DIR`]:
/// its designs kept in moonlet are `designs/<slug>/` there (X101).
pub const MOONLET_FOLDER: &str = "designs";

/// One place a session's designs are kept (X101): a folder every path is
/// resolved inside, the session's worktree or its own folder under
/// `~/.moonlet/design/.sessions/`, and the design folder in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shelf {
    pub root: std::path::PathBuf,
    pub folder: String,
}

/// A design to keep in moonlet for a session whose agent was not given its
/// folder when it started (X101): it is given from its next message.
#[derive(Debug, thiserror::Error)]
#[error("The agent can write designs in {0} from its next message. Send a message, then make the design again.")]
pub struct NoSessionDir(pub String);

/// The workspace a session's own folder belongs to, in
/// `.sessions/<session id>.toml`, outside the folder its agent may write.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct SessionRecord {
    workspace: String,
}

/// What moving a session's designs kept in moonlet into its workspace did
/// (X101): the workspace, each design moved by its slug before and after,
/// and each left with why.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Adopted {
    pub workspace: String,
    pub moved: Vec<(String, String)>,
    pub left: Vec<(String, String)>,
}

/// Whether a project keeps its session designs in moonlet rather than in
/// its worktrees: its config's `[design] store = "moonlet"` (X101).
pub fn keeps_in_moonlet(config: &moonlet_proto::types::ProjectConfig) -> bool {
    config.design.store.as_deref() == Some("moonlet")
}

/// Where the agent saves a screenshot of each built screen after
/// implementing a session design, `<page>.png`, in its folder under
/// [`SIDE_DIR`] (X65), for the PR's Design and build.
pub const BUILT_DIR: &str = "built";

impl Store {
    /// Makes a session design named `name` on the workspace's design system
    /// `system` in the worktree's design folder `folder`, and returns it:
    /// `design.toml` with the anchor its system was copied at, `pages/`,
    /// `assets/` and the system's styles pinned in `system/`; then its
    /// comments, history and the whole system for its agent to read in
    /// `.moonlet/design/<slug>/`. A name already used in the folder gets a
    /// ` 2` (` 3`, …). Every write goes through the worktree as a handle.
    #[allow(clippy::too_many_arguments)]
    pub fn create_session_design(
        &self,
        workspace: &str,
        system: &str,
        session: &str,
        worktree: &Path,
        folder: &str,
        name: &str,
        brief: &str,
        now: u64,
    ) -> Result<DesignAt> {
        let config = DesignConfig {
            name: name.trim().to_string(),
            system: system.to_string(),
            anchor: None,
            brief: brief.to_string(),
            viewport: super::designs::desktop(),
            created_at: now,
            session: None,
            pages: BTreeMap::new(),
        };
        self.make_session_design(workspace, config, session, worktree, folder, None, |_| {
            Ok(())
        })
    }

    /// Makes a session design from `config` (its name numbered when the
    /// folder has it already, the anchor its system is copied at recorded)
    /// with its folders and copies, then has `fill` write into it; one that
    /// fails is removed whole.
    fn make_session_design(
        &self,
        workspace: &str,
        mut config: DesignConfig,
        session: &str,
        worktree: &Path,
        folder: &str,
        slug: Option<&str>,
        fill: impl FnOnce(&DesignAt) -> Result<()>,
    ) -> Result<DesignAt> {
        if config.name.is_empty() {
            bail!("a design needs a name");
        }
        check_folder(folder)?;
        check_new_folder(folder)?;
        let Ok(system_dir) = self.system_dir(workspace, &config.system) else {
            return Err(NoSystem(config.system).into());
        };
        config.anchor = self.system_anchor(workspace, &config.system)?;
        // A slug of its own, numbered when the folder has it; or the one
        // given, which another design never makes way for.
        let slug = match slug {
            None => {
                let (name_n, slug) = fsx::create_numbered_inside(
                    worktree,
                    Path::new(folder),
                    &config.name,
                    "design",
                )?;
                config.name = name_n;
                slug
            }
            Some(slug) => match fsx::create_dir_in(worktree, Path::new(folder), slug) {
                Ok(()) => slug.to_string(),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                    return Err(DesignTaken(format!("{folder}/{slug}")).into());
                }
                Err(e) => return Err(e.into()),
            },
        };
        let at = session_at(session, worktree, folder, &slug);
        let written = (|| -> Result<()> {
            for sub in ["pages", "assets"] {
                fsx::make_dirs_inside(&at.root, &at.in_dir(sub))?;
            }
            fsx::write_inside(
                &at.root,
                &at.root.join(at.in_dir(DESIGN_FILE)),
                toml::to_string(&config)?.as_bytes(),
            )?;
            make_side(&at)?;
            copy_system(&at, &system_dir)?;
            fill(&at)
        })();
        // A creation that fails leaves nothing behind, so its name is free again.
        if let Err(e) = written {
            let _ = fsx::remove_dir_inside(&at.root, &at.folder());
            let _ = fsx::remove_dir_inside(&at.root, &at.root.join(&at.side));
            return Err(e);
        }
        Ok(at)
    }

    /// The session designs in a worktree's design folder `folder`: each
    /// folder of its own with a `design.toml` that was made in the worktree
    /// (see [`made_here`]), by its address. A worktree without the folder
    /// has none.
    pub fn session_design_ats(
        &self,
        session: &str,
        worktree: &Path,
        folder: &str,
    ) -> Result<Vec<DesignAt>> {
        check_folder(folder)?;
        if !fsx::is_dir_inside(worktree, Path::new(folder))? {
            return Ok(Vec::new());
        }
        let mut out = Vec::new();
        for e in std::fs::read_dir(worktree.join(folder))?.flatten() {
            // A link is not a design, wherever it points.
            if !e.file_type().is_ok_and(|t| t.is_dir()) {
                continue;
            }
            let slug = e.file_name().to_string_lossy().into_owned();
            if super::place::check_slug(&slug).is_err() {
                continue;
            }
            let at = session_at(session, worktree, folder, &slug);
            // Only a folder with a design.toml is a design, and only one made
            // in this worktree is the session's.
            if std::fs::symlink_metadata(at.root.join(at.in_dir(DESIGN_FILE))).is_ok()
                && made_here(worktree, &slug)
            {
                out.push(at);
            }
        }
        Ok(out)
    }

    /// A session design as `design.list` gives it, with its session and
    /// whether the workspace's design system was synced since it pinned
    /// it; one whose `design.toml` cannot be read lists with its error.
    pub fn session_design_info(&self, at: &DesignAt, workspace: &str) -> DesignInfo {
        let side = Some(at.root.join(&at.side).display().to_string());
        match self.design(at) {
            Ok(info) => DesignInfo {
                system_updated: self.session_system_updated(at, workspace).unwrap_or(false),
                side,
                ..info
            },
            Err(err) => DesignInfo {
                session: match &at.place {
                    Place::Session(s) => Some(s.clone()),
                    Place::Workspace(_) => None,
                },
                side,
                ..DesignInfo::unreadable(
                    &at.slug,
                    DesignKind::Session,
                    at.folder().display().to_string(),
                    format!("{err:#}"),
                )
            },
        }
    }

    /// The session designs in a worktree's design folder, by name, as
    /// `design.list` gives them (see [`Store::session_design_info`]).
    pub fn session_designs(
        &self,
        session: &str,
        worktree: &Path,
        folder: &str,
        workspace: &str,
    ) -> Result<Vec<DesignInfo>> {
        let mut out: Vec<DesignInfo> = self
            .session_design_ats(session, worktree, folder)?
            .iter()
            .map(|at| self.session_design_info(at, workspace))
            .collect();
        out.sort_by_key(|d| (d.name.to_lowercase(), d.slug.clone()));
        Ok(out)
    }

    /// A session's own folder for the designs its project keeps in moonlet,
    /// `~/.moonlet/design/.sessions/<session id>/` (X101); it may not be
    /// there.
    pub fn session_dir(&self, session: &str) -> Result<std::path::PathBuf> {
        if !super::store::is_name(session) {
            bail!("bad session \"{session}\"");
        }
        Ok(self.root()?.join(SESSIONS_DIR).join(session))
    }

    /// Where this member keeps its read-only copies of another member's
    /// session's designs (X128), laid out like the session's own folder:
    /// `~/.moonlet/design/.copies/sessions/<session id>/`. It may not be
    /// there.
    pub fn copy_shelf(&self, session: &str) -> Result<Shelf> {
        if !super::store::is_name(session) {
            bail!("bad session \"{session}\"");
        }
        Ok(Shelf { root: self.root()?.join(COPIES_DIR).join("sessions").join(session), folder: MOONLET_FOLDER.to_string() })
    }

    /// [`Self::copy_shelf`], made when missing, never through a link.
    pub fn make_copy_shelf(&self, session: &str) -> Result<Shelf> {
        let shelf = self.copy_shelf(session)?;
        let root = self.root()?;
        fsx::make_dirs_inside(root, shelf.root.strip_prefix(root)?)?;
        Ok(shelf)
    }

    /// Makes a session's own folder (private), when missing, and records
    /// the workspace it belongs to beside it. Gives the folder, which its
    /// agent is let work in.
    pub fn make_session_dir(&self, session: &str, workspace: &str) -> Result<std::path::PathBuf> {
        let dir = self.session_dir(session)?;
        let sessions = dir.parent().context("no sessions folder")?;
        crate::paths::ensure_private_dir(sessions)?;
        crate::paths::ensure_private_dir(&dir)?;
        let record = SessionRecord { workspace: workspace.to_string() };
        fsx::write_inside(sessions, &sessions.join(format!("{session}.toml")), toml::to_string(&record)?.as_bytes())?;
        Ok(dir)
    }

    /// Whether a session has its own folder: a folder, not a link.
    fn has_session_dir(&self, session: &str) -> bool {
        self.session_dir(session)
            .ok()
            .and_then(|d| std::fs::symlink_metadata(d).ok())
            .is_some_and(|m| m.is_dir())
    }

    /// Where a new session design of `session` is made: in its own folder
    /// when its project keeps its designs in moonlet, which its agent must
    /// have been given ([`NoSessionDir`] otherwise); else in the worktree's
    /// design folder `folder`.
    pub fn new_design_shelf(
        &self,
        session: &str,
        worktree: &Path,
        folder: &str,
        in_moonlet: bool,
    ) -> Result<Shelf> {
        if !in_moonlet {
            check_folder(folder)?;
            return Ok(Shelf { root: worktree.to_path_buf(), folder: folder.to_string() });
        }
        let dir = self.session_dir(session)?;
        if !self.has_session_dir(session) {
            return Err(NoSessionDir(dir.display().to_string()).into());
        }
        Ok(Shelf { root: dir, folder: MOONLET_FOLDER.to_string() })
    }

    /// Where a session's designs are (X101): its own folder under
    /// [`SESSIONS_DIR`] when it has one, then its worktree's design folder
    /// `folder`.
    pub fn session_shelves(&self, session: &str, worktree: &Path, folder: &str) -> Vec<Shelf> {
        let mut out = Vec::new();
        if self.has_session_dir(session)
            && let Ok(dir) = self.session_dir(session)
        {
            out.push(Shelf { root: dir, folder: MOONLET_FOLDER.to_string() });
        }
        out.push(Shelf { root: worktree.to_path_buf(), folder: folder.to_string() });
        out
    }

    /// A session's designs on each of its `shelves` in turn (see
    /// [`Store::session_design_ats`]); a slug already found on an earlier
    /// one is left out of the later ones.
    pub fn session_design_ats_on(&self, session: &str, shelves: &[Shelf]) -> Result<Vec<DesignAt>> {
        let mut out: Vec<DesignAt> = Vec::new();
        for shelf in shelves {
            for at in self.session_design_ats(session, &shelf.root, &shelf.folder)? {
                if !out.iter().any(|o| o.slug == at.slug) {
                    out.push(at);
                }
            }
        }
        Ok(out)
    }

    /// A session's designs as `design.list` gives them: those of each of its
    /// `shelves` by name, in the shelves' order, a slug once.
    pub fn session_designs_on(&self, session: &str, shelves: &[Shelf], workspace: &str) -> Result<Vec<DesignInfo>> {
        let mut out: Vec<DesignInfo> = Vec::new();
        for shelf in shelves {
            let mut these = self.session_designs(session, &shelf.root, &shelf.folder, workspace)?;
            these.retain(|d| !out.iter().any(|o| o.slug == d.slug));
            out.extend(these);
        }
        Ok(out)
    }

    /// The sessions with a folder of their own under [`SESSIONS_DIR`], by
    /// id: those whose designs are still to move once archived or gone.
    pub fn session_dirs(&self) -> Result<Vec<String>> {
        let sessions = self.root()?.join(SESSIONS_DIR);
        let Some(entries) = fsx::read_dir_if_there(&sessions)? else {
            return Ok(Vec::new());
        };
        let mut out: Vec<String> = entries
            .flatten()
            .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        out.sort();
        Ok(out)
    }

    /// Turns each design `session` keeps in moonlet into a workspace design
    /// of the workspace its folder was made for (X101), as its session is
    /// archived: its pages, linking the workspace's live design system, its
    /// labels, viewport, brief, assets and comments; its snapshots are not
    /// kept. A name the workspace has gets a ` 2`. One that cannot be made
    /// (its design system is gone) stays, and so do the session's folder
    /// and its record, for the next try; once every design is moved, both
    /// are removed.
    pub fn adopt_session_designs(&self, session: &str, now: u64) -> Result<Adopted> {
        if !self.has_session_dir(session) {
            return Ok(Adopted::default());
        }
        let dir = self.session_dir(session)?;
        let sessions = dir.parent().context("no sessions folder")?.to_path_buf();
        let record = sessions.join(format!("{session}.toml"));
        let text = fsx::read_inside(&sessions, &record)
            .with_context(|| format!("cannot read which workspace session {session}'s designs are of"))?;
        let workspace = toml::from_str::<SessionRecord>(&text)?.workspace;
        let mut ats = self.session_design_ats(session, &dir, MOONLET_FOLDER)?;
        ats.sort_by(|a, b| a.slug.cmp(&b.slug));
        let mut done = Adopted { workspace: workspace.clone(), ..Adopted::default() };
        for at in ats {
            match self.adopt_one(&at, &workspace, now) {
                Ok(slug) => {
                    fsx::remove_dir_inside(&at.root, &at.folder())?;
                    fsx::remove_dir_inside(&at.root, &at.root.join(&at.side))?;
                    done.moved.push((at.slug.clone(), slug));
                }
                Err(e) => done.left.push((at.slug.clone(), format!("{e:#}"))),
            }
        }
        if done.left.is_empty() {
            fsx::remove_dir_inside(&sessions, &dir)?;
            fsx::remove_file_inside(&sessions, &record)?;
        }
        Ok(done)
    }

    /// **Move to workspace** (X104): one session design, in the worktree or
    /// kept in moonlet, made a workspace design of `workspace` as archiving
    /// makes one, then taken out of the session: its folder and its
    /// comments folder are removed. One that cannot be made stays as it
    /// was. Gives its slug in the workspace.
    pub fn adopt_session_design(&self, at: &DesignAt, workspace: &str, now: u64) -> Result<String> {
        let slug = self.adopt_one(at, workspace, now)?;
        self.remove_design(at)?;
        Ok(slug)
    }

    /// A copy of design `at`, a session's or a workspace's, made a workspace
    /// design of `workspace` with its pages, labels, viewport, brief, assets
    /// and comments, never its snapshots (X114). Gives its slug there.
    pub fn copy_design_to(&self, at: &DesignAt, workspace: &str, now: u64) -> Result<String> {
        self.adopt_one(at, workspace, now)
    }

    /// One session design made a workspace design of `workspace`, its
    /// comments with it; gives its slug there.
    fn adopt_one(&self, at: &DesignAt, workspace: &str, now: u64) -> Result<String> {
        let config = super::designs::read_design_config(at)?;
        let files = fsx::read_tree(&at.root, &at.dir)?
            .into_iter()
            .filter(|(rel, _)| rel.starts_with("pages/") || rel.starts_with("assets/"))
            .collect();
        // Its comments, read before anything is made: none there is none to
        // keep, but one there that cannot be read refuses it, so none is lost.
        let comments_file = at.in_side(super::comments::COMMENTS_FILE);
        let comments = match std::fs::symlink_metadata(at.root.join(&comments_file)) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            _ => Some(fsx::read_file_inside(&at.root, &comments_file).context("cannot read its comments")?),
        };
        let name = config.name.clone();
        let from = super::project::ProjectDesign { config, files };
        let slug = self.create_from_project(workspace, &name, &from, now)?;
        if let Some(comments) = comments {
            let to = self.workspace_design(workspace, &slug)?;
            // One whose comments cannot be written is not made at all.
            if let Err(e) = fsx::write_inside(&to.root, &to.root.join(to.in_side(super::comments::COMMENTS_FILE)), &comments) {
                // One left behind is said, so it is never taken for a move.
                if let Err(left) = self.remove_design(&to) {
                    return Err(e.context(format!("cannot write its comments, nor remove {} again: {left:#}", to.folder().display())));
                }
                return Err(e.context("cannot write its comments"));
            }
        }
        Ok(slug)
    }

    /// The design system's sync anchor: the SHA-256 of its `_ds_sync.json`
    /// in hex; none before its first sync.
    pub fn system_anchor(&self, workspace: &str, system: &str) -> Result<Option<String>> {
        let dir = self.system_dir(workspace, system)?;
        let file = Path::new(super::anchor::FILE);
        if std::fs::symlink_metadata(dir.join(file))
            .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
        {
            return Ok(None);
        }
        let bytes = fsx::read_file_inside(&dir, file)?;
        Ok(Some(crate::hash::sha256_hex(&bytes)))
    }
}

impl Store {
    /// Whether the design system was synced since the session design
    /// pinned it: its anchor now is not the one in `design.toml`.
    pub fn session_system_updated(&self, at: &DesignAt, workspace: &str) -> Result<bool> {
        let config = self.design_config(at)?;
        Ok(self.system_anchor(workspace, &config.system)? != config.anchor)
    }

    /// Replaces both copies of a session design's design system with the
    /// system as it is now, records its anchor in `design.toml` (the rest of
    /// the file as it was), and lists the cards that changed since the
    /// anchor recorded. Every folder it writes aside is in the design's
    /// folder under [`SIDE_DIR`], which git ignores:
    ///
    /// 1. Both copies as the recorded anchor names them are kept first, whole
    ///    ([`KEPT_PINNED`], [`KEPT_SIDE`]), each written aside and renamed in.
    ///    Kept ones an earlier Update left, stopped before its anchor, are
    ///    used as they are. The cards that changed are read from them.
    /// 2. The new copies are written whole ([`STAGED_PINNED`],
    ///    [`STAGED_SIDE`]).
    /// 3. Each is swapped with the copy in place in one step
    ///    ([`fsx::swap_inside`]), so neither is ever missing; where the
    ///    filesystem cannot swap, the copy in place is removed and the new
    ///    one renamed in, the place empty between them.
    /// 4. The anchor is recorded.
    ///
    /// The kept copies are removed only once all of it is done. A step that
    /// fails writes the kept copies back in place, and removes them only once
    /// both read back as kept; else they stay, for the next Update.
    pub fn update_session_system(
        &self,
        at: &DesignAt,
        workspace: &str,
    ) -> Result<DesignSystemUpdated> {
        let config = self.design_config(at)?;
        let Ok(system_dir) = self.system_dir(workspace, &config.system) else {
            return Err(NoSystem(config.system).into());
        };
        let anchor = self.system_anchor(workspace, &config.system)?;
        let (styles, all) = system_copies(&system_dir)?;
        let places = [at.in_dir(SYSTEM_DIR), at.in_side(SYSTEM_DIR)];
        let staged = [at.in_side(STAGED_PINNED), at.in_side(STAGED_SIDE)];
        let kept = [at.in_side(KEPT_PINNED), at.in_side(KEPT_SIDE)];
        let keeping = [at.in_side(KEEPING_PINNED), at.in_side(KEEPING_SIDE)];
        let root = |rel: &Path| at.root.join(rel);
        let remove = |rel: &Path| {
            if let Err(e) = fsx::remove_dir_inside(&at.root, &root(rel)) {
                tracing::warn!("cannot remove {}: {e:#}", root(rel).display());
            }
        };
        // 1. The copies the recorded anchor names, kept whole.
        let valid = kept.iter().all(|k| fsx::is_dir_inside(&at.root, k).unwrap_or(false))
            && anchor_of(&fsx::read_tree(&at.root, &kept[1])?) == config.anchor;
        let made_kept = !valid;
        if made_kept {
            let keep = (|| -> Result<()> {
                for ((place, keeping), kept) in places.iter().zip(&keeping).zip(&kept) {
                    let copy = fsx::read_tree(&at.root, place)?;
                    fsx::remove_dir_inside(&at.root, &root(keeping))?;
                    fsx::make_dirs_inside(&at.root, keeping)?;
                    fsx::write_tree(&at.root, keeping, Path::new(""), &copy, true)?;
                    fsx::remove_dir_inside(&at.root, &root(kept))?;
                    fsx::rename_inside(&at.root, &root(keeping), &root(kept))?;
                }
                Ok(())
            })();
            if let Err(e) = keep {
                for folder in keeping.iter().chain(&kept) {
                    remove(folder);
                }
                return Err(e);
            }
        }
        let before = fsx::read_tree(&at.root, &kept[1])?;
        let cards = changed_cards(&before, &all);
        // 2.–4. Written, put in place, and the anchor recorded.
        let done = (|| -> Result<()> {
            for (folder, files) in staged.iter().zip([&styles, &all]) {
                fsx::remove_dir_inside(&at.root, &root(folder))?;
                fsx::make_dirs_inside(&at.root, folder)?;
                fsx::write_tree(&at.root, folder, Path::new(""), files, true)?;
            }
            for (place, new) in places.iter().zip(&staged) {
                // A copy missing from its place swaps with an empty folder.
                fsx::make_dirs_inside(&at.root, place)?;
                if !fsx::swap_inside(&at.root, place, new)? {
                    tracing::info!("{} cannot be swapped in one step: replacing it", root(place).display());
                    fsx::remove_dir_inside(&at.root, &root(place))?;
                    fsx::rename_inside(&at.root, &root(new), &root(place))?;
                }
            }
            fsx::update_inside(&at.root, &at.in_dir(DESIGN_FILE), |text| {
                let mut doc: toml_edit::DocumentMut = text
                    .parse()
                    .with_context(|| format!("cannot read {DESIGN_FILE}"))?;
                match &anchor {
                    Some(a) => doc["anchor"] = toml_edit::value(a.as_str()),
                    None => {
                        doc.remove("anchor");
                    }
                }
                Ok(doc.to_string())
            })
        })();
        if let Err(e) = done {
            // The kept copies back in place, and gone only once they are.
            let mut back = true;
            for (place, kept) in places.iter().zip(&kept) {
                let restored = (|| -> Result<bool> {
                    let copy = fsx::read_tree(&at.root, kept)?;
                    fsx::make_dirs_inside(&at.root, place)?;
                    fsx::write_tree(&at.root, place, Path::new(""), &copy, true)?;
                    Ok(fsx::read_tree(&at.root, place)? == copy)
                })();
                match restored {
                    Ok(true) => {}
                    Ok(false) => {
                        back = false;
                        tracing::warn!("{} does not read back as kept after a failed update", root(place).display());
                    }
                    Err(err) => {
                        back = false;
                        tracing::warn!("cannot put back {} after a failed update: {err:#}", root(place).display());
                    }
                }
            }
            for folder in &staged {
                remove(folder);
            }
            if back {
                for folder in &kept {
                    remove(folder);
                }
            }
            return Err(e);
        }
        for folder in staged.iter().chain(&kept) {
            remove(folder);
        }
        Ok(DesignSystemUpdated { anchor, cards })
    }
}

/// Where an update writes a session design's pinned styles, and its copy
/// for the agent, before putting each in place: folders of the design's own
/// folder under [`SIDE_DIR`], which git ignores.
const STAGED_PINNED: &str = ".update-pinned";
const STAGED_SIDE: &str = ".update-system";

/// Where an update keeps both copies as the recorded anchor names them,
/// until it is done or has put them back, and where it writes them first.
const KEPT_PINNED: &str = ".update-kept-pinned";
const KEPT_SIDE: &str = ".update-kept-system";
const KEEPING_PINNED: &str = ".update-keeping-pinned";
const KEEPING_SIDE: &str = ".update-keeping-system";

/// Whether `name`, in a session design's folder under [`SIDE_DIR`], is a
/// folder an Update writes aside (staged or kept copies), none of the
/// design's files.
pub(super) fn is_update_folder(name: &str) -> bool {
    name.starts_with(".update-")
}

/// The sync anchor a copy of a design system names: the SHA-256 of its
/// `_ds_sync.json`, as [`Store::system_anchor`] reads it.
fn anchor_of(copy: &Tree) -> Option<String> {
    copy.get(super::anchor::FILE).map(|b| crate::hash::sha256_hex(b))
}

impl Store {
    /// Copies the workspace design `from` into the worktree as a session
    /// design of session `session` (Build it): the pages in `pages` (each
    /// must be one of its pages) with their labels, linking the copy's
    /// pinned styles, all of `assets/`, and its design system copied as a
    /// new session design's is. Returns the session design. `from` records
    /// the session only once it is saved, with [`Store::record_build`].
    #[allow(clippy::too_many_arguments)]
    pub fn copy_to_session(
        &self,
        from: &DesignAt,
        pages: &[String],
        session: &str,
        worktree: &Path,
        folder: &str,
        now: u64,
    ) -> Result<DesignAt> {
        let Place::Workspace(workspace) = &from.place else {
            bail!("only a workspace design is copied into a session");
        };
        let config = self.design_config(from)?;
        // Its pages read first: one it does not have refuses the copy before
        // anything is made.
        let link = super::designs::styles_link(from, &config.system);
        let mut kept = BTreeMap::new();
        for page in pages {
            let path = super::pages::page_path(page)?;
            let bytes = fsx::read_file_inside(&from.root, &from.in_dir(&path))
                .map_err(|_| super::pages::BadPage(page.clone()))?;
            let text =
                String::from_utf8_lossy(&bytes).replace(&link, super::designs::SESSION_STYLES);
            kept.insert(path, text.into_bytes());
        }
        let assets = fsx::read_tree(&from.root, &from.in_dir("assets"))?;
        let copy = DesignConfig {
            anchor: None,
            created_at: now,
            session: None,
            pages: config
                .pages
                .iter()
                .filter(|(name, _)| pages.contains(name))
                .map(|(n, p)| (n.clone(), p.clone()))
                .collect(),
            ..config
        };
        // Its own slug, which Build it's attachments name before the copy.
        let slug = Some(from.slug.as_str());
        self.make_session_design(workspace, copy, session, worktree, folder, slug, |at| {
            for (path, text) in &kept {
                fsx::write_inside(&at.root, &at.root.join(at.in_dir(path)), text)?;
            }
            fsx::write_tree(&at.root, &at.dir, Path::new("assets"), &assets, true)
        })
    }

    /// Records in the workspace design `from` the session it is built in,
    /// `session` in its `design.toml` (the rest of it as it was): once that
    /// session is saved, so it never names one that was not made.
    pub fn record_build(&self, from: &DesignAt, session: &str) -> Result<()> {
        fsx::update_inside(&from.root, &from.in_dir(DESIGN_FILE), |text| {
            let mut doc: toml_edit::DocumentMut = text
                .parse()
                .with_context(|| format!("cannot read {DESIGN_FILE}"))?;
            doc["session"] = toml_edit::value(session);
            Ok(doc.to_string())
        })
    }

    /// Refuses pages a design does not have, by their names (`index`).
    pub fn has_pages(&self, at: &DesignAt, pages: &[String]) -> Result<()> {
        for page in pages {
            let path = super::pages::page_path(page)?;
            if fsx::read_file_inside(&at.root, &at.in_dir(&path)).is_err() {
                return Err(super::pages::BadPage(page.clone()).into());
            }
        }
        Ok(())
    }
}

/// The cards (`.html` files of a card folder, never a proposal) that are
/// new, changed or removed in `after` against `before`, by path.
fn changed_cards(
    before: &BTreeMap<String, Vec<u8>>,
    after: &BTreeMap<String, Vec<u8>>,
) -> Vec<DesignCardChange> {
    let is_card = |path: &str| {
        super::check::CARD_DIRS
            .iter()
            .any(|d| path.starts_with(&format!("{d}/")))
            && path.ends_with(".html")
            && !path.ends_with(".proposed.html")
    };
    let paths: std::collections::BTreeSet<&String> = before.keys().chain(after.keys()).collect();
    paths
        .into_iter()
        .filter(|p| is_card(p))
        .filter_map(|p| {
            let change = match (before.get(p), after.get(p)) {
                (None, Some(_)) => CardChange::New,
                (Some(_), None) => CardChange::Removed,
                (Some(a), Some(b)) if a != b => CardChange::Changed,
                _ => return None,
            };
            Some(DesignCardChange {
                path: p.clone(),
                change,
            })
        })
        .collect()
}

/// The folder of a project's session designs in its worktrees: its
/// config's `[design] dir`, else [`DEFAULT_DIR`]. One that is not a folder
/// inside the worktree is refused.
pub fn design_folder(config: &moonlet_proto::types::ProjectConfig) -> Result<String> {
    let folder = config.design.dir.as_deref().unwrap_or(DEFAULT_DIR);
    check_folder(folder)?;
    Ok(folder.to_string())
}

/// The session design `slug` of session `session`, whose worktree is
/// `worktree` and design folder `folder`: it must have a `design.toml` of
/// its own, reached through no link from the worktree, and have been made
/// in the worktree (see [`made_here`]).
pub fn session_design(
    session: &str,
    worktree: &Path,
    folder: &str,
    slug: &str,
) -> Result<DesignAt> {
    super::place::check_slug(slug)?;
    check_folder(folder)?;
    let at = session_at(session, worktree, folder, slug);
    if fsx::read_file_inside(&at.root, &at.in_dir(DESIGN_FILE)).is_err()
        || !made_here(worktree, slug)
    {
        bail!("no design \"{slug}\" in {}", at.folder().display());
    }
    Ok(at)
}

/// A session's design `slug` on the first of its `shelves` that has it
/// (see [`session_design`]).
/// Session design `slug`'s place on `shelf`, there or not (X128): where a
/// copy of it is put.
pub fn session_place(session: &str, shelf: &Shelf, slug: &str) -> DesignAt {
    DesignAt::of_session(&shelf.root, &shelf.folder, SIDE_DIR, session, slug)
}

pub fn session_design_on(session: &str, shelves: &[Shelf], slug: &str) -> Result<DesignAt> {
    let mut last = None;
    for shelf in shelves {
        match session_design(session, &shelf.root, &shelf.folder, slug) {
            Ok(at) => return Ok(at),
            Err(e) => last = Some(e),
        }
    }
    Err(last.unwrap_or_else(|| anyhow::anyhow!("no design \"{slug}\"")))
}

/// A file of a session's designs (see [`session_file`]) from the first of
/// its `shelves` holding the design its path names, so a slug on two is
/// served from the one its listing gives.
pub fn session_file_on(shelves: &[Shelf], rel: &str) -> Result<Vec<u8>> {
    let slug = rel.split('/').next().unwrap_or_default();
    let slug = slug.split_once('@').map_or(slug, |(s, _)| s);
    let holds = |shelf: &Shelf| {
        super::place::check_slug(slug).is_ok()
            && made_here(&shelf.root, slug)
            && fsx::read_file_inside(&shelf.root, &Path::new(&shelf.folder).join(slug).join(DESIGN_FILE)).is_ok()
    };
    match shelves.iter().find(|s| holds(s)) {
        Some(shelf) => session_file(&shelf.root, &shelf.folder, rel),
        None => Err(anyhow::anyhow!("{rel} is no file of a session design")),
    }
}

/// The file of a worktree's session designs the canvas asks for
/// (`design.file`), by its path in the design folder `folder`:
/// `<slug>/<file>` a file of that design's folder, and a snapshot's
/// `<slug>@<n>/pages/…` or `assets/…`, kept in
/// `.moonlet/design/<slug>/history/<n>/`, at the design's own depth, so its
/// `../system/styles.css` (`<slug>@<n>/system/…`) is the design's pinned
/// copy, as its pages' is; and `<slug>@built/<page>.png`, the screenshot of
/// a page's built screen in `.moonlet/design/<slug>/built/`. No part is empty, `.` or `..`, and the slug's
/// folder is a design's, with a `design.toml` of its own. The folder the
/// file is in (the design's, or the snapshot's) is reached from the
/// worktree through folders of its own, never a link, so it is inside the
/// worktree; and the file, its links followed, must be inside that folder:
/// never elsewhere in the worktree, nor outside it. Returns the file's
/// bytes, read through that folder opened once as a handle, so a folder
/// swapped for a link meanwhile is never followed: no path is resolved
/// again after the checks.
pub fn session_file(worktree: &Path, folder: &str, rel: &str) -> Result<Vec<u8>> {
    check_folder(folder)?;
    let no_file = || anyhow::anyhow!("{rel} is no file of a session design");
    let parts: Vec<&str> = rel.split('/').collect();
    let [first, rest @ ..] = parts.as_slice() else {
        return Err(no_file());
    };
    if rest.is_empty()
        || !rest
            .iter()
            .all(|p| !p.is_empty() && *p != "." && *p != "..")
    {
        return Err(no_file());
    }
    let (slug, beside) = match first.split_once('@') {
        Some((slug, BUILT_DIR)) => (slug, Beside::Built),
        Some((slug, n)) if super::history::is_number(n) => (slug, Beside::Snapshot(n)),
        Some(_) => return Err(no_file()),
        None => (*first, Beside::Design),
    };
    super::place::check_slug(slug).map_err(|_| no_file())?;
    let design = Path::new(folder).join(slug);
    // Only a session design's: a folder with a design.toml of its own,
    // never a link, made in this worktree.
    if fsx::read_file_inside(worktree, &design.join(DESIGN_FILE)).is_err()
        || !made_here(worktree, slug)
    {
        return Err(no_file());
    }
    let base = match (beside, rest) {
        (Beside::Design, _) | (Beside::Snapshot(_), ["system", ..]) => design,
        (Beside::Snapshot(n), ["pages" | "assets", ..]) => Path::new(SIDE_DIR)
            .join(slug)
            .join(super::history::HISTORY_DIR)
            .join(n),
        // Only a page's screenshot, right in the folder.
        (Beside::Built, [png])
            if png
                .strip_suffix(".png")
                .is_some_and(super::pages::is_page_name) =>
        {
            Path::new(SIDE_DIR).join(slug).join(BUILT_DIR)
        }
        _ => return Err(no_file()),
    };
    // The folder reached with no link on the way from the worktree, and the
    // file read through it, never through a path resolved again.
    fsx::read_beneath(worktree, &base, Path::new(&rest.join("/"))).map_err(|_| no_file())
}

/// Whether the design `slug` of a worktree's design folder was made in that
/// worktree, so it is its session's: it has its folder under [`SIDE_DIR`],
/// a folder of its own on a path with no link. Only a session design's
/// making makes that folder, and git ignores it, so it is never on a base
/// branch: a design merged there and checked out with the worktree has
/// none, and is a project design only.
pub(super) fn made_here(worktree: &Path, slug: &str) -> bool {
    fsx::is_dir_inside(worktree, &Path::new(SIDE_DIR).join(slug)).unwrap_or(false)
}

/// Which folder a path of [`session_file`] names by its first part: the
/// design's own (`<slug>`), a snapshot's (`<slug>@<n>`) or the built
/// screenshots' (`<slug>@built`).
enum Beside<'a> {
    Design,
    Snapshot(&'a str),
    Built,
}

/// A session design's address: `<folder>/<slug>/` in the worktree, its
/// comments and history in `.moonlet/design/<slug>/`.
fn session_at(session: &str, worktree: &Path, folder: &str, slug: &str) -> DesignAt {
    DesignAt::of_session(worktree, folder, SIDE_DIR, session, slug)
}

/// A session design's whole copy of its design system, in its folder under
/// [`SIDE_DIR`]: a folder of its own on a path with no link.
pub(super) fn system_copy(at: &DesignAt) -> Result<std::path::PathBuf> {
    let rel = at.in_side(SYSTEM_DIR);
    if !fsx::is_dir_inside(&at.root, &rel)? {
        bail!("{} has no copy of its design system", at.slug);
    }
    Ok(at.root.join(rel))
}

/// A design folder: a path inside the worktree, made only of folder names.
fn check_folder(folder: &str) -> Result<()> {
    let plain = Path::new(folder)
        .components()
        .all(|c| matches!(c, std::path::Component::Normal(_)));
    if folder.is_empty() || !plain {
        bail!("the design folder {folder:?} is not a folder inside the worktree");
    }
    Ok(())
}

/// A design folder a new session design may be made in: one outside
/// `.moonlet/`, whatever its case (APFS ignores it), which holds the session
/// designs' own folders git ignores: committed files would be ignored
/// there, and making a design's own folder could remove its `design.toml`.
/// A config naming one still loads, and the designs already there are read.
fn check_new_folder(folder: &str) -> Result<()> {
    let moonlet = Path::new(SIDE_DIR).components().next().map(|c| c.as_os_str().to_string_lossy().into_owned()).unwrap_or_default();
    let first = Path::new(folder).components().next().map(|c| c.as_os_str().to_string_lossy().into_owned()).unwrap_or_default();
    if first.eq_ignore_ascii_case(&moonlet) {
        bail!("the design folder {folder:?} is inside .moonlet/, which git ignores: pick one outside it");
    }
    Ok(())
}

/// The design's folder under [`SIDE_DIR`], made afresh (one left by a
/// design of the same name before is removed), and the `.gitignore` of `*`
/// that keeps that folder out of git.
fn make_side(at: &DesignAt) -> Result<()> {
    let side = Path::new(SIDE_DIR);
    fsx::make_dirs_inside(&at.root, side)?;
    fsx::write_inside(&at.root, &at.root.join(side.join(".gitignore")), b"*\n")?;
    fsx::remove_dir_inside(&at.root, &at.root.join(&at.side))?;
    fsx::make_dirs_inside(&at.root, &at.in_side(super::history::HISTORY_DIR))?;
    fsx::write_inside(
        &at.root,
        &at.root.join(at.in_side(super::comments::COMMENTS_FILE)),
        b"[]\n",
    )
}

/// A file of a design system a page needs to render: its own styles (every
/// stylesheet at its top, imported or not, its tokens and its fonts) and the
/// component stylesheets. Never a proposal waiting for the user (X64).
fn is_style(path: &str) -> bool {
    let component_css = path.starts_with("components/")
        && path.ends_with(".css")
        && !path.ends_with(".proposed.css");
    super::anchor::is_system_style(path) || component_css
}

/// Copies the design system in `system_dir` into the design: its styles
/// pinned in `system/` beside the pages, and all of it in its folder under
/// [`SIDE_DIR`] for its agent to read (but its `config.toml`, the sync's
/// settings). Each copy is made exactly, so a file
/// the system no longer has goes too. Links and hidden files are left out.
fn copy_system(at: &DesignAt, system_dir: &Path) -> Result<()> {
    let (styles, all) = system_copies(system_dir)?;
    fsx::write_tree(&at.root, &at.dir, Path::new(SYSTEM_DIR), &styles, true)?;
    fsx::write_tree(&at.root, &at.side, Path::new(SYSTEM_DIR), &all, true)
}

/// Files by their paths in a folder, with their bytes.
type Tree = BTreeMap<String, Vec<u8>>;

/// What a design's two copies of the design system in `system_dir` hold:
/// its styles, pinned beside the pages, and all of it but its
/// `config.toml`, for its agent.
fn system_copies(system_dir: &Path) -> Result<(Tree, Tree)> {
    let mut all = fsx::read_tree(system_dir, Path::new(""))
        .with_context(|| format!("cannot read {}", system_dir.display()))?;
    // The sync's own settings: nothing a design is made from.
    all.remove(super::store::CONFIG);
    let styles: Tree = all
        .iter()
        .filter(|(path, _)| is_style(path))
        .map(|(p, b)| (p.clone(), b.clone()))
        .collect();
    Ok((styles, all))
}


#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    /// A workspace `w1` with the design system `moonlet-desktop`, synced:
    /// its styles, a button's card and layout, and its anchor.
    pub(crate) fn store_with_synced_system() -> (tempfile::TempDir, Store) {
        let home = tempfile::tempdir().unwrap();
        let store = Store::new(home.path());
        store
            .create_system(
                "w1",
                "moonlet desktop",
                vec![],
                super::super::store::Cover::Core,
                1,
            )
            .unwrap();
        let system = home.path().join("design/library/systems/moonlet-desktop");
        for (path, text) in SYSTEM {
            std::fs::create_dir_all(system.join(path).parent().unwrap()).unwrap();
            std::fs::write(system.join(path), text).unwrap();
        }
        (home, store)
    }

    pub(crate) const SYSTEM: [(&str, &str); 10] = [
        (
            "styles.css",
            "@import \"tokens/colors.css\";\n@import \"fonts/fonts.css\";\n@import \"components.css\";\n",
        ),
        (
            "components.css",
            "@import \"components/buttons/button/button.css\";\n",
        ),
        ("tokens/colors.css", ":root { --color-accent: #3b82f6; }\n"),
        (
            "fonts/fonts.css",
            "@font-face { font-family: Inter; src: url(\"Inter.woff2\"); }\n",
        ),
        (
            "components/buttons/button/button.css",
            ".btn { color: var(--color-accent); }\n",
        ),
        (
            "components/buttons/button/button.html",
            "<!-- @dsCard group=\"Buttons\" -->\n<button class=\"btn\">Run</button>\n",
        ),
        (
            "components/buttons/button/button.prompt.md",
            "Use .btn for every button.\n",
        ),
        (
            "ui_kits/app/settings.html",
            "<!-- @dsCard group=\"Layouts\" -->\n<main></main>\n",
        ),
        ("README.md", "# moonlet desktop\n"),
        ("_ds_sync.json", "{\"cards\":{}}\n"),
    ];

    /// Every file under `dir`, by its path in it, with its text.
    pub(crate) fn files(dir: &Path) -> BTreeMap<String, String> {
        let mut out = BTreeMap::new();
        let mut stack = vec![dir.to_path_buf()];
        while let Some(at) = stack.pop() {
            for e in std::fs::read_dir(&at).unwrap().flatten() {
                if e.file_type().unwrap().is_dir() {
                    stack.push(e.path());
                } else {
                    let rel = e.path().strip_prefix(dir).unwrap().display().to_string();
                    out.insert(rel, std::fs::read_to_string(e.path()).unwrap());
                }
            }
        }
        out
    }

    #[test]
    fn a_stylesheet_at_the_systems_top_that_its_styles_import_is_pinned_too() {
        // The moonlet system's components.css starts with `@import "base.css";`:
        // without it a page's icons fill black and its text loses the font.
        let (home, store) = store_with_synced_system();
        let system = home.path().join("design/library/systems/moonlet-desktop");
        std::fs::write(
            system.join("components.css"),
            "@import \"base.css\";\n@import \"components/buttons/button/button.css\";\n",
        )
        .unwrap();
        std::fs::write(system.join("base.css"), ".icon { fill: none; }\n").unwrap();
        std::fs::write(system.join("base.proposed.css"), ".icon { fill: red; }\n").unwrap();
        let worktree = tempfile::tempdir().unwrap();
        store
            .create_session_design(
                "w1",
                "moonlet-desktop",
                "s1",
                worktree.path(),
                "docs/design",
                "Settings page",
                "",
                1,
            )
            .unwrap();
        let pinned = files(&worktree.path().join("docs/design/settings-page/system"));
        assert_eq!(pinned.get("base.css").map(String::as_str), Some(".icon { fill: none; }\n"));
        // A proposal waiting for the user is still left out (X64).
        assert!(!pinned.contains_key("base.proposed.css"));
    }

    #[test]
    fn a_session_design_is_made_under_the_worktrees_design_folder_with_its_systems_styles_pinned_at_its_anchor()
     {
        let (_home, store) = store_with_synced_system();
        let worktree = tempfile::tempdir().unwrap();
        let at = store
            .create_session_design(
                "w1",
                "moonlet-desktop",
                "s1",
                worktree.path(),
                "docs/design",
                "Settings page",
                "A settings page with General and Git sections",
                1_761_200_000_000,
            )
            .unwrap();
        assert_eq!(
            (at.slug.as_str(), at.folder()),
            (
                "settings-page",
                worktree.path().join("docs/design/settings-page")
            )
        );
        let dir = worktree.path().join("docs/design/settings-page");
        assert_eq!(
            std::fs::read_to_string(dir.join("design.toml")).unwrap(),
            "name = \"Settings page\"
system = \"moonlet-desktop\"
anchor = \"6f55dcc238ccfc8725b622913747cf8242355fe9bac58983b1541ddc901df4a4\"
brief = \"A settings page with General and Git sections\"
viewport = \"1440x900\"
created_at = 1761200000000
"
        );
        for folder in ["pages", "assets"] {
            assert!(dir.join(folder).is_dir(), "{folder}");
        }
        // Only the styles: what a page needs to render, nothing the agent reads.
        assert_eq!(
            files(&dir.join("system")).into_keys().collect::<Vec<_>>(),
            [
                "components.css",
                "components/buttons/button/button.css",
                "fonts/fonts.css",
                "styles.css",
                "tokens/colors.css",
            ]
        );
        assert_eq!(
            std::fs::read_to_string(dir.join("system/tokens/colors.css")).unwrap(),
            ":root { --color-accent: #3b82f6; }\n"
        );
        // A name used in the folder gets a number, as a workspace design's does.
        let again = store
            .create_session_design(
                "w1",
                "moonlet-desktop",
                "s1",
                worktree.path(),
                "docs/design",
                "Settings page",
                "",
                2,
            )
            .unwrap();
        assert_eq!(again.slug, "settings-page-2");
    }

    /// `git` in `dir`, its output.
    fn git(dir: &Path, args: &[&str]) -> String {
        let out = std::process::Command::new("git")
            .args(args)
            .current_dir(dir)
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?}");
        String::from_utf8(out.stdout).unwrap()
    }

    #[test]
    fn a_session_designs_comments_history_and_whole_system_live_in_the_worktrees_moonlet_folder_which_git_ignores()
     {
        let (_home, store) = store_with_synced_system();
        let worktree = tempfile::tempdir().unwrap();
        git(worktree.path(), &["init", "-q", "-b", "main"]);
        store
            .create_session_design(
                "w1",
                "moonlet-desktop",
                "s1",
                worktree.path(),
                "docs/design",
                "Settings page",
                "",
                1,
            )
            .unwrap();
        // What git sees: the design, never its comments, history or copy.
        assert_eq!(
            git(
                worktree.path(),
                &["status", "--porcelain", "--untracked-files=all"]
            ),
            "?? docs/design/settings-page/design.toml
?? docs/design/settings-page/system/components.css
?? docs/design/settings-page/system/components/buttons/button/button.css
?? docs/design/settings-page/system/fonts/fonts.css
?? docs/design/settings-page/system/styles.css
?? docs/design/settings-page/system/tokens/colors.css
"
        );
        let moonlet = worktree.path().join(".moonlet/design");
        assert_eq!(
            std::fs::read_to_string(moonlet.join(".gitignore")).unwrap(),
            "*\n"
        );
        let side = moonlet.join("settings-page");
        assert_eq!(
            std::fs::read_to_string(side.join("comments.json")).unwrap(),
            "[]\n"
        );
        assert!(side.join("history").is_dir());
        // The whole design system, for the session's agent to read.
        assert_eq!(
            files(&side.join("system")),
            SYSTEM
                .iter()
                .map(|(p, t)| (p.to_string(), t.to_string()))
                .collect()
        );
    }

    /// A project config with `[design] store = "moonlet"` (X101).
    fn kept_in_moonlet() -> moonlet_proto::types::ProjectConfig {
        let mut config = moonlet_proto::types::ProjectConfig::default();
        config.design.store = Some("moonlet".into());
        config
    }

    /// X101: in a project that keeps its session designs in moonlet, a new
    /// session design is made in the session's own folder under
    /// `~/.moonlet/design/.sessions/`, its comments, history and system
    /// copy beside it, and nothing at all in the worktree.
    #[test]
    fn a_session_design_kept_in_moonlet_is_made_in_the_sessions_design_folder_and_nothing_in_its_worktree() {
        use std::os::unix::fs::PermissionsExt;
        let (home, store) = store_with_synced_system();
        let worktree = tempfile::tempdir().unwrap();
        let wt = worktree.path();
        let dir = store.make_session_dir("s1", "w1").unwrap();
        assert_eq!(dir, home.path().join("design/.sessions/s1"));
        assert_eq!(std::fs::metadata(&dir).unwrap().permissions().mode() & 0o777, 0o700);
        let shelf = store.new_design_shelf("s1", wt, "docs/design", keeps_in_moonlet(&kept_in_moonlet())).unwrap();
        let at = store
            .create_session_design("w1", "moonlet-desktop", "s1", &shelf.root, &shelf.folder, "Settings page", "b", 1)
            .unwrap();
        assert_eq!(at.folder(), home.path().join("design/.sessions/s1/designs/settings-page"));
        let made = files(&dir);
        assert!(made.contains_key("designs/settings-page/design.toml"), "{:?}", made.keys());
        assert!(made.contains_key("designs/settings-page/system/styles.css"));
        assert_eq!(made.get(".moonlet/design/settings-page/system/README.md").map(String::as_str), Some("# moonlet desktop\n"));
        assert_eq!(made.get(".moonlet/design/settings-page/comments.json").map(String::as_str), Some("[]\n"));
        assert_eq!(files(wt), BTreeMap::new());
        // A second of the same name is numbered there.
        let again = store
            .create_session_design("w1", "moonlet-desktop", "s1", &shelf.root, &shelf.folder, "Settings page", "b", 2)
            .unwrap();
        assert_eq!(again.slug, "settings-page-2");
        // A project keeping them in the project makes them in the worktree.
        let in_project = store.new_design_shelf("s1", wt, "docs/design", keeps_in_moonlet(&moonlet_proto::types::ProjectConfig::default())).unwrap();
        assert_eq!((in_project.root.as_path(), in_project.folder.as_str()), (wt, "docs/design"));
    }

    /// X101: a session whose project's setting changed while it was open
    /// has designs in both places: those of its own folder, then those of
    /// its worktree; a slug in both is its own folder's. Each is reached,
    /// and its files served, where it is.
    #[test]
    fn a_sessions_designs_are_those_of_its_design_folder_then_of_its_worktree() {
        let (_home, store) = store_with_synced_system();
        let worktree = tempfile::tempdir().unwrap();
        let wt = worktree.path();
        let make = |shelf: &Shelf, name: &str| {
            store.create_session_design("w1", "moonlet-desktop", "s1", &shelf.root, &shelf.folder, name, "b", 1).unwrap()
        };
        let in_wt = store.new_design_shelf("s1", wt, "docs/design", false).unwrap();
        make(&in_wt, "Onboarding");
        make(&in_wt, "Settings page");
        // Before the session has its own folder, only the worktree's.
        let listed = |store: &Store| -> Vec<(String, String)> {
            store
                .session_designs_on("s1", &store.session_shelves("s1", wt, "docs/design"), "w1")
                .unwrap()
                .into_iter()
                .map(|d| (d.slug, d.path))
                .collect()
        };
        assert_eq!(listed(&store).len(), 2);
        let dir = store.make_session_dir("s1", "w1").unwrap();
        let mine = store.new_design_shelf("s1", wt, "docs/design", true).unwrap();
        let at = make(&mine, "Settings page");
        std::fs::write(at.folder().join("pages/index.html"), "<body data-mid=\"m1\">mine</body>").unwrap();
        std::fs::write(wt.join("docs/design/settings-page/pages/index.html"), "<body data-mid=\"m1\">worktree</body>").unwrap();
        make(&mine, "Billing");
        let wt_s = wt.display().to_string();
        let dir_s = dir.display().to_string();
        assert_eq!(
            listed(&store),
            vec![
                ("billing".to_string(), format!("{dir_s}/designs/billing")),
                ("settings-page".to_string(), format!("{dir_s}/designs/settings-page")),
                ("onboarding".to_string(), format!("{wt_s}/docs/design/onboarding")),
            ]
        );
        let shelves = store.session_shelves("s1", wt, "docs/design");
        assert_eq!(session_design_on("s1", &shelves, "settings-page").unwrap().folder(), dir.join("designs/settings-page"));
        assert_eq!(session_design_on("s1", &shelves, "onboarding").unwrap().folder(), wt.join("docs/design/onboarding"));
        assert!(session_design_on("s1", &shelves, "nothing").is_err());
        assert_eq!(session_file_on(&shelves, "settings-page/pages/index.html").unwrap(), b"<body data-mid=\"m1\">mine</body>");
        assert!(session_file_on(&shelves, "onboarding/design.toml").is_ok());
        // Its side folder, for its agent: the system copy and built screenshots.
        let info = store.session_design_info(&session_design_on("s1", &shelves, "billing").unwrap(), "w1");
        assert_eq!(info.side.as_deref(), Some(format!("{dir_s}/.moonlet/design/billing").as_str()));
        let info = store.session_design_info(&session_design_on("s1", &shelves, "onboarding").unwrap(), "w1");
        assert_eq!(info.side.as_deref(), Some(format!("{wt_s}/.moonlet/design/onboarding").as_str()));
    }

    /// X101: when its session is archived, each design kept in moonlet
    /// becomes a workspace design of the session's workspace: its pages
    /// linking the live design system, its labels, viewport, brief, assets
    /// and comments; a name the workspace has gets a ` 2`. One that cannot
    /// be moved stays, with the session's folder and its record; once every
    /// design is moved, both go. The workspace is the one recorded.
    #[test]
    fn archiving_turns_a_sessions_designs_kept_in_moonlet_into_workspace_designs() {
        let (home, store) = store_with_synced_system();
        let worktree = tempfile::tempdir().unwrap();
        let dir = store.make_session_dir("s1", "w1").unwrap();
        assert_eq!(std::fs::read_to_string(home.path().join("design/.sessions/s1.toml")).unwrap(), "workspace = \"w1\"\n");
        let mine = store.new_design_shelf("s1", worktree.path(), "docs/design", true).unwrap();
        let make = |name: &str| store.create_session_design("w1", "moonlet-desktop", "s1", &mine.root, &mine.folder, name, "Settings", 1).unwrap();
        let settings = make("Settings page");
        let page = "<head><link rel=\"stylesheet\" href=\"../system/styles.css\"></head><body data-mid=\"m1\">Git</body>\n";
        std::fs::write(settings.folder().join("pages/index.html"), page).unwrap();
        std::fs::write(settings.folder().join("assets/logo.svg"), "<svg/>").unwrap();
        let toml_file = settings.folder().join("design.toml");
        let text = std::fs::read_to_string(&toml_file).unwrap().replace("viewport = \"1440x900\"", "viewport = \"390x844\"");
        std::fs::write(&toml_file, format!("{text}\n[pages.index]\nlabel = \"rows\"\n")).unwrap();
        let comments = "[{\"id\":1,\"page\":\"index\",\"mid\":\"m1\",\"text\":\"Bigger\",\"state\":\"open\"}]\n";
        std::fs::write(dir.join(".moonlet/design/settings-page/comments.json"), comments).unwrap();
        make("Onboarding");
        store.create_design("w1", "Onboarding", "moonlet-desktop", "b", 1).unwrap();
        // One whose design system is gone cannot be moved.
        let lost = make("Lost");
        let text = std::fs::read_to_string(lost.folder().join("design.toml")).unwrap().replace("system = \"moonlet-desktop\"", "system = \"gone\"");
        std::fs::write(lost.folder().join("design.toml"), text).unwrap();

        let adopted = store.adopt_session_designs("s1", 2).unwrap();
        assert_eq!(adopted.moved, vec![("onboarding".to_string(), "onboarding-2".to_string()), ("settings-page".to_string(), "settings-page".to_string())]);
        assert_eq!(adopted.left.iter().map(|(slug, _)| slug.as_str()).collect::<Vec<_>>(), ["lost"]);
        assert_eq!(adopted.workspace, "w1");
        let moved = home.path().join("design/w1/designs/settings-page");
        assert_eq!(
            std::fs::read_to_string(moved.join("pages/index.html")).unwrap(),
            page.replace("../system/styles.css", "../../../systems/moonlet-desktop/styles.css")
        );
        assert_eq!(std::fs::read_to_string(moved.join("assets/logo.svg")).unwrap(), "<svg/>");
        assert_eq!(std::fs::read_to_string(moved.join("comments.json")).unwrap(), comments);
        let listed = store.designs("w1").unwrap();
        let info = listed.iter().find(|d| d.slug == "settings-page").unwrap();
        assert_eq!((info.viewport.as_str(), info.brief.as_str(), info.pages[0].label.as_deref()), ("390x844", "Settings", Some("rows")));
        assert_eq!(listed.iter().find(|d| d.slug == "onboarding-2").map(|d| d.name.as_str()), Some("Onboarding 2"));
        // The one left stays, with the folder and its record.
        assert!(dir.join("designs/lost/design.toml").is_file());
        assert!(!dir.join("designs/settings-page").exists());
        assert!(home.path().join("design/.sessions/s1.toml").is_file());
        // Once it can be moved, the folder and the record go.
        let text = std::fs::read_to_string(dir.join("designs/lost/design.toml")).unwrap().replace("system = \"gone\"", "system = \"moonlet-desktop\"");
        std::fs::write(dir.join("designs/lost/design.toml"), text).unwrap();
        assert_eq!(store.session_dirs().unwrap(), ["s1"]);
        let adopted = store.adopt_session_designs("s1", 3).unwrap();
        assert_eq!(adopted.moved, vec![("lost".to_string(), "lost".to_string())]);
        assert!(!dir.exists());
        assert!(!home.path().join("design/.sessions/s1.toml").exists());
        assert_eq!(store.session_dirs().unwrap(), Vec::<String>::new());
        // A session with no folder has nothing to move.
        assert_eq!(store.adopt_session_designs("s2", 4).unwrap().moved, vec![]);
    }

    /// X104: **Move to workspace** makes one session design, in the
    /// worktree or kept in moonlet, a workspace design of the session's
    /// workspace, as archiving does (X101): its pages linking the live
    /// design system, its labels, viewport, brief, assets and comments; a
    /// name the workspace has gets a ` 2`. It then leaves the session: its
    /// folder and its comments folder are gone, and the session's listing
    /// no longer has it.
    #[test]
    fn moving_a_session_design_to_the_workspace_makes_it_a_workspace_design_and_takes_it_out_of_the_session() {
        let (home, store) = store_with_synced_system();
        let worktree = tempfile::tempdir().unwrap();
        let wt = worktree.path();
        let in_wt = store.new_design_shelf("s1", wt, "docs/design", false).unwrap();
        let settings = store.create_session_design("w1", "moonlet-desktop", "s1", &in_wt.root, &in_wt.folder, "Settings page", "Settings", 1).unwrap();
        let page = "<head><link rel=\"stylesheet\" href=\"../system/styles.css\"></head><body data-mid=\"m1\">Git</body>\n";
        std::fs::write(wt.join("docs/design/settings-page/pages/index.html"), page).unwrap();
        std::fs::write(wt.join("docs/design/settings-page/assets/logo.svg"), "<svg/>").unwrap();
        let toml_file = wt.join("docs/design/settings-page/design.toml");
        let text = std::fs::read_to_string(&toml_file).unwrap().replace("viewport = \"1440x900\"", "viewport = \"390x844\"");
        std::fs::write(&toml_file, format!("{text}\n[pages.index]\nlabel = \"rows\"\n")).unwrap();
        let comments = "[{\"id\":1,\"page\":\"index\",\"mid\":\"m1\",\"text\":\"Bigger\",\"state\":\"open\"}]\n";
        std::fs::write(wt.join(".moonlet/design/settings-page/comments.json"), comments).unwrap();
        assert!(store.take_snapshot(&settings, super::super::history::Take::AgentTurn, 1).unwrap().is_some());
        store.create_session_design("w1", "moonlet-desktop", "s1", &in_wt.root, &in_wt.folder, "Billing", "b", 1).unwrap();
        // One kept in moonlet, whose name the workspace has already.
        store.make_session_dir("s1", "w1").unwrap();
        let mine = store.new_design_shelf("s1", wt, "docs/design", true).unwrap();
        let onboarding = store.create_session_design("w1", "moonlet-desktop", "s1", &mine.root, &mine.folder, "Onboarding", "b", 1).unwrap();
        store.create_design("w1", "Onboarding", "moonlet-desktop", "b", 1).unwrap();

        assert_eq!(store.adopt_session_design(&settings, "w1", 2).unwrap(), "settings-page");
        let moved = home.path().join("design/w1/designs/settings-page");
        assert_eq!(
            std::fs::read_to_string(moved.join("pages/index.html")).unwrap(),
            "<head><link rel=\"stylesheet\" href=\"../../../systems/moonlet-desktop/styles.css\"></head><body data-mid=\"m1\">Git</body>\n"
        );
        assert_eq!(std::fs::read_to_string(moved.join("assets/logo.svg")).unwrap(), "<svg/>");
        assert_eq!(std::fs::read_to_string(moved.join("comments.json")).unwrap(), comments);
        // Its snapshots are not kept.
        assert!(store.history(&store.workspace_design("w1", "settings-page").unwrap()).unwrap().is_empty());
        let info = store.designs("w1").unwrap().into_iter().find(|d| d.slug == "settings-page").unwrap();
        assert_eq!((info.name.as_str(), info.viewport.as_str(), info.brief.as_str(), info.pages[0].label.as_deref()), ("Settings page", "390x844", "Settings", Some("rows")));
        // Out of the worktree, its comments folder too.
        assert!(!wt.join("docs/design/settings-page").exists());
        assert!(!wt.join(".moonlet/design/settings-page").exists());

        assert_eq!(store.adopt_session_design(&onboarding, "w1", 3).unwrap(), "onboarding-2");
        assert_eq!(store.designs("w1").unwrap().iter().find(|d| d.slug == "onboarding-2").map(|d| d.name.as_str()), Some("Onboarding 2"));
        assert!(!home.path().join("design/.sessions/s1/designs/onboarding").exists());
        assert!(!home.path().join("design/.sessions/s1/.moonlet/design/onboarding").exists());
        assert!(home.path().join("design/.sessions/s1/.moonlet/design").is_dir());

        let left: Vec<String> = store
            .session_designs_on("s1", &store.session_shelves("s1", wt, "docs/design"), "w1")
            .unwrap()
            .into_iter()
            .map(|d| d.slug)
            .collect();
        assert_eq!(left, ["billing"]);
    }

    /// X104: a session design whose comments are there but cannot be read
    /// is refused before anything is made, and stays with its comments, so
    /// none is lost.
    #[test]
    fn a_session_design_whose_comments_cannot_be_read_is_not_moved_and_stays() {
        let (home, store) = store_with_synced_system();
        let worktree = tempfile::tempdir().unwrap();
        let wt = worktree.path();
        let shelf = store.new_design_shelf("s1", wt, "docs/design", false).unwrap();
        let at = store.create_session_design("w1", "moonlet-desktop", "s1", &shelf.root, &shelf.folder, "Pricing", "b", 1).unwrap();
        // A folder where the file should be: there, but not readable as one.
        let _ = std::fs::remove_file(wt.join(".moonlet/design/pricing/comments.json"));
        std::fs::create_dir_all(wt.join(".moonlet/design/pricing/comments.json")).unwrap();

        assert!(store.adopt_session_design(&at, "w1", 2).is_err());
        assert!(wt.join("docs/design/pricing/design.toml").is_file());
        assert!(wt.join(".moonlet/design/pricing/comments.json").is_dir());
        assert!(!home.path().join("design/w1/designs/pricing").exists());
    }

    /// X104: a moved design whose comments cannot be written in the
    /// workspace is not made there: the move is refused, the workspace has
    /// no design of that name, and the session design stays.
    #[test]
    fn a_session_design_whose_comments_cannot_be_written_in_the_workspace_is_not_made_there() {
        let (home, store) = store_with_synced_system();
        let worktree = tempfile::tempdir().unwrap();
        let wt = worktree.path();
        let shelf = store.new_design_shelf("s1", wt, "docs/design", false).unwrap();
        let at = store.create_session_design("w1", "moonlet-desktop", "s1", &shelf.root, &shelf.folder, "Pricing", "b", 1).unwrap();
        std::fs::write(wt.join(".moonlet/design/pricing/comments.json"), "[{\"id\":1}]\n").unwrap();
        // Making the design writes its empty comments first; the copy is the second write.
        let target = home.path().join("design/w1/designs/pricing/comments.json");
        let mut writes = 0;
        fsx::BEFORE_WRITE.set(Some(Box::new(move |p| {
            if p == target {
                writes += 1;
                if writes == 2 {
                    bail!("disk full");
                }
            }
            Ok(())
        })));
        let moved = store.adopt_session_design(&at, "w1", 2);
        fsx::BEFORE_WRITE.set(None);

        assert!(moved.is_err());
        assert!(!home.path().join("design/w1/designs/pricing").exists());
        assert!(wt.join("docs/design/pricing/design.toml").is_file());
        assert_eq!(std::fs::read_to_string(wt.join(".moonlet/design/pricing/comments.json")).unwrap(), "[{\"id\":1}]\n");
    }

    /// X104: a session design whose design system is gone cannot be a
    /// workspace design, so it is refused and stays in the session.
    #[test]
    fn a_session_design_whose_system_is_gone_is_not_moved_and_stays() {
        let (home, store) = store_with_synced_system();
        let worktree = tempfile::tempdir().unwrap();
        let wt = worktree.path();
        let shelf = store.new_design_shelf("s1", wt, "docs/design", false).unwrap();
        let lost = store.create_session_design("w1", "moonlet-desktop", "s1", &shelf.root, &shelf.folder, "Lost", "b", 1).unwrap();
        let toml_file = wt.join("docs/design/lost/design.toml");
        let text = std::fs::read_to_string(&toml_file).unwrap().replace("system = \"moonlet-desktop\"", "system = \"gone\"");
        std::fs::write(&toml_file, text).unwrap();

        assert!(store.adopt_session_design(&lost, "w1", 2).is_err());
        assert!(toml_file.is_file());
        assert!(wt.join(".moonlet/design/lost").is_dir());
        assert!(!home.path().join("design/w1/designs/lost").exists());
    }

    #[test]
    fn the_design_folder_is_docs_design_unless_the_projects_config_sets_one_inside_the_worktree() {
        let repo = tempfile::tempdir().unwrap();
        let config = |text: Option<&str>| {
            std::fs::create_dir_all(repo.path().join(".moonlet")).unwrap();
            let file = repo.path().join(".moonlet/config.toml");
            match text {
                Some(t) => std::fs::write(&file, t).unwrap(),
                None => {
                    let _ = std::fs::remove_file(&file);
                }
            }
            design_folder(&crate::session::read_config(repo.path()))
        };
        assert_eq!(config(None).unwrap(), "docs/design");
        assert_eq!(config(Some("run = \"pnpm dev\"\n")).unwrap(), "docs/design");
        assert_eq!(
            config(Some("[design]\ndir = \"design/prototypes\"\n")).unwrap(),
            "design/prototypes"
        );
        for outside in ["../prototypes", "/tmp/prototypes", "design/../..", ""] {
            let text = format!("[design]\ndir = {outside:?}\n");
            assert!(config(Some(&text)).is_err(), "{outside}");
        }
    }

    /// X65: a design folder in `.moonlet/`, whatever its case, which holds
    /// the session designs' own folders git ignores, is refused when a
    /// session design is made there, so a design's committed files never
    /// land there and making its own folder never removes its
    /// `design.toml`; a project config that names one still loads, and the
    /// designs already there are listed as before.
    #[test]
    fn a_design_folder_in_moonlets_own_folder_is_refused_for_a_new_design_and_still_loads() {
        let (_home, store) = store_with_synced_system();
        for inside in [".moonlet/design", ".moonlet", ".moonlet/designs", ".Moonlet/design", ".MOONLET/prototypes"] {
            let mut config = moonlet_proto::types::ProjectConfig::default();
            config.design.dir = Some(inside.into());
            assert_eq!(design_folder(&config).unwrap(), inside);
            let worktree = tempfile::tempdir().unwrap();
            let made = store.create_session_design("w1", "moonlet-desktop", "s1", worktree.path(), inside, "Settings page", "b", 1);
            assert_eq!(
                made.map(|at| at.slug).map_err(|e| e.to_string()),
                Err(format!("the design folder \"{inside}\" is inside .moonlet/, which git ignores: pick one outside it")),
            );
            assert_eq!(files(worktree.path()), BTreeMap::new(), "{inside}");
        }
        // A design made there before keeps loading.
        let worktree = tempfile::tempdir().unwrap();
        let wt = worktree.path();
        std::fs::create_dir_all(wt.join(".moonlet/designs/onboarding/pages")).unwrap();
        std::fs::write(wt.join(".moonlet/designs/onboarding/design.toml"), "name = \"Onboarding\"\nsystem = \"moonlet-desktop\"\n").unwrap();
        std::fs::create_dir_all(wt.join(".moonlet/design/onboarding")).unwrap();
        let listed: Vec<String> = store.session_design_ats("s1", wt, ".moonlet/designs").unwrap().into_iter().map(|at| at.slug).collect();
        assert_eq!(listed, ["onboarding"]);
    }

    #[test]
    fn a_session_design_is_found_in_its_worktree_but_never_through_a_link_or_outside_it() {
        let (_home, store) = store_with_synced_system();
        let worktree = tempfile::tempdir().unwrap();
        let made = store
            .create_session_design(
                "w1",
                "moonlet-desktop",
                "s1",
                worktree.path(),
                "docs/design",
                "Settings page",
                "",
                1,
            )
            .unwrap();
        let found = session_design("s1", worktree.path(), "docs/design", "settings-page").unwrap();
        assert_eq!(found, made);
        assert_eq!(
            (
                found.root.as_path(),
                found.dir.as_path(),
                found.side.as_path()
            ),
            (
                worktree.path(),
                Path::new("docs/design/settings-page"),
                Path::new(".moonlet/design/settings-page")
            )
        );
        // Names that are no design's, or that climb out.
        for slug in ["nope", "../settings-page", "settings-page@1", ""] {
            assert!(
                session_design("s1", worktree.path(), "docs/design", slug).is_err(),
                "{slug}"
            );
        }
        assert!(session_design("s1", worktree.path(), "../design", "settings-page").is_err());
        let outside = tempfile::tempdir().unwrap();
        // A design folder that is a link out of the worktree.
        std::os::unix::fs::symlink(outside.path(), worktree.path().join("linked")).unwrap();
        assert!(
            store
                .create_session_design(
                    "w1",
                    "moonlet-desktop",
                    "s1",
                    worktree.path(),
                    "linked/design",
                    "x",
                    "",
                    1
                )
                .is_err()
        );
        assert_eq!(std::fs::read_dir(outside.path()).unwrap().count(), 0);
        // A design that is a link to one outside.
        std::fs::create_dir_all(outside.path().join("evil")).unwrap();
        std::fs::write(
            outside.path().join("evil/design.toml"),
            "name = \"x\"\nsystem = \"y\"\n",
        )
        .unwrap();
        std::os::unix::fs::symlink(
            outside.path().join("evil"),
            worktree.path().join("docs/design/evil"),
        )
        .unwrap();
        assert!(session_design("s1", worktree.path(), "docs/design", "evil").is_err());
        // A .moonlet that is a link out: nothing is written through it.
        let other = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(outside.path(), other.path().join(".moonlet")).unwrap();
        assert!(
            store
                .create_session_design(
                    "w1",
                    "moonlet-desktop",
                    "s2",
                    other.path(),
                    "docs/design",
                    "x",
                    "",
                    1
                )
                .is_err()
        );
        assert!(!outside.path().join("design").exists());
        assert!(!other.path().join("docs/design/x").exists());
    }

    #[test]
    fn only_a_design_folder_with_its_folder_under_moonlet_design_is_a_session_design_never_one_merged_on_the_base_branch()
     {
        let (_home, store) = store_with_synced_system();
        let worktree = tempfile::tempdir().unwrap();
        let wt = worktree.path().canonicalize().unwrap();
        store
            .create_session_design(
                "w1",
                "moonlet-desktop",
                "s1",
                &wt,
                "docs/design",
                "Settings page",
                "",
                1,
            )
            .unwrap();
        // A design merged on the base branch, checked out with the worktree:
        // its committed files only, no folder under .moonlet/design/.
        let merged = wt.join("docs/design/onboarding");
        std::fs::create_dir_all(merged.join("pages")).unwrap();
        std::fs::write(
            merged.join("design.toml"),
            "name = \"Onboarding\"\nsystem = \"moonlet-desktop\"\n",
        )
        .unwrap();
        std::fs::write(merged.join("pages/index.html"), "<p>merged</p>\n").unwrap();
        let listed: Vec<String> = store
            .session_designs("s1", &wt, "docs/design", "w1")
            .unwrap()
            .into_iter()
            .map(|d| d.slug)
            .collect();
        assert_eq!(listed, ["settings-page"]);
        assert!(session_design("s1", &wt, "docs/design", "settings-page").is_ok());
        assert_eq!(
            session_design("s1", &wt, "docs/design", "onboarding")
                .unwrap_err()
                .to_string(),
            format!("no design \"onboarding\" in {}", merged.display())
        );
        assert!(session_file(&wt, "docs/design", "onboarding/pages/index.html").is_err());
    }

    #[test]
    fn updating_a_session_designs_system_replaces_both_copies_records_the_new_anchor_and_lists_the_changed_cards()
     {
        let (home, store) = store_with_synced_system();
        let worktree = tempfile::tempdir().unwrap();
        let at = store
            .create_session_design(
                "w1",
                "moonlet-desktop",
                "s1",
                worktree.path(),
                "docs/design",
                "Settings page",
                "b",
                1,
            )
            .unwrap();
        assert!(!store.session_system_updated(&at, "w1").unwrap());
        // The design system synced again.
        let system = home.path().join("design/library/systems/moonlet-desktop");
        std::fs::write(
            system.join("tokens/colors.css"),
            ":root { --color-accent: #2563eb; }\n",
        )
        .unwrap();
        std::fs::write(
            system.join("components/buttons/button/button.html"),
            "<!-- @dsCard group=\"Buttons\" -->\n<button class=\"btn\">Run tests</button>\n",
        )
        .unwrap();
        std::fs::create_dir_all(system.join("components/forms/field")).unwrap();
        std::fs::write(
            system.join("components/forms/field/field.html"),
            "<!-- @dsCard group=\"Forms\" -->\n<input class=\"field\">\n",
        )
        .unwrap();
        std::fs::remove_file(system.join("ui_kits/app/settings.html")).unwrap();
        std::fs::write(
            system.join("_ds_sync.json"),
            "{\"cards\":{\"components/buttons/button/button.html\":{}}}\n",
        )
        .unwrap();
        assert!(store.session_system_updated(&at, "w1").unwrap());
        let updated = store.update_session_system(&at, "w1").unwrap();
        let change = |path: &str, change: CardChange| DesignCardChange {
            path: path.into(),
            change,
        };
        assert_eq!(
            updated,
            moonlet_proto::methods::DesignSystemUpdated {
                anchor: Some(
                    "c8927a57a423efa36791952c3c820cb62eccbc94a69cb2f6d8be80b7663e7ba6".into()
                ),
                cards: vec![
                    change("components/buttons/button/button.html", CardChange::Changed),
                    change("components/forms/field/field.html", CardChange::New),
                    change("ui_kits/app/settings.html", CardChange::Removed),
                ],
            }
        );
        let dir = worktree.path().join("docs/design/settings-page");
        assert_eq!(
            std::fs::read_to_string(dir.join("system/tokens/colors.css")).unwrap(),
            ":root { --color-accent: #2563eb; }\n"
        );
        let side = worktree.path().join(".moonlet/design/settings-page/system");
        assert!(!side.join("ui_kits/app/settings.html").exists());
        assert_eq!(
            std::fs::read_to_string(side.join("components/forms/field/field.html")).unwrap(),
            "<!-- @dsCard group=\"Forms\" -->\n<input class=\"field\">\n"
        );
        assert_eq!(
            std::fs::read_to_string(dir.join("design.toml")).unwrap(),
            "name = \"Settings page\"
system = \"moonlet-desktop\"
anchor = \"c8927a57a423efa36791952c3c820cb62eccbc94a69cb2f6d8be80b7663e7ba6\"
brief = \"b\"
viewport = \"1440x900\"
created_at = 1
"
        );
        assert!(!store.session_system_updated(&at, "w1").unwrap());
    }

    /// X65: an update of a session design's system that fails partway, a
    /// write into the agent's copy or into `design.toml` failing, leaves
    /// both copies and `design.toml` as they were, so a retry lists the
    /// cards that changed since the anchor recorded.
    #[test]
    fn a_session_designs_system_update_that_fails_partway_changes_nothing_and_a_retry_lists_the_changed_cards()
     {
        let (home, store) = store_with_synced_system();
        let worktree = tempfile::tempdir().unwrap();
        let at = store
            .create_session_design(
                "w1",
                "moonlet-desktop",
                "s1",
                worktree.path(),
                "docs/design",
                "Settings page",
                "b",
                1,
            )
            .unwrap();
        let both = || {
            (
                files(&worktree.path().join("docs/design/settings-page")),
                files(&worktree.path().join(".moonlet/design/settings-page")),
            )
        };
        let before = both();
        // The design system synced again.
        let system = home.path().join("design/library/systems/moonlet-desktop");
        std::fs::write(system.join("tokens/colors.css"), ":root { --color-accent: #2563eb; }\n").unwrap();
        std::fs::write(
            system.join("components/buttons/button/button.html"),
            "<!-- @dsCard group=\"Buttons\" -->\n<button class=\"btn\">Run tests</button>\n",
        )
        .unwrap();
        std::fs::write(system.join("_ds_sync.json"), "{\"cards\":{\"components/buttons/button/button.html\":{}}}\n").unwrap();
        let side = worktree.path().join(".moonlet/design/settings-page");
        let toml = worktree.path().join("docs/design/settings-page/design.toml");
        type Fails = Box<dyn Fn(&Path) -> bool>;
        let failing: [(&str, Fails); 2] =
            [("the agent's copy", Box::new(move |p: &Path| p.starts_with(&side))), ("design.toml", Box::new(move |p: &Path| p == toml))];
        for (what, fails) in failing {
            fsx::BEFORE_WRITE.set(Some(Box::new(move |p| if fails(p) { bail!("disk full") } else { Ok(()) })));
            let failed = store.update_session_system(&at, "w1");
            fsx::BEFORE_WRITE.set(None);
            assert_eq!(failed.map_err(|e| e.to_string()), Err("disk full".to_string()), "{what}");
            assert!(both() == before, "an update whose write of {what} failed left the design changed");
            assert!(store.session_system_updated(&at, "w1").unwrap());
        }
        let updated = store.update_session_system(&at, "w1").unwrap();
        assert_eq!(
            updated.cards,
            vec![DesignCardChange { path: "components/buttons/button/button.html".into(), change: CardChange::Changed }]
        );
        assert_eq!(
            std::fs::read_to_string(worktree.path().join("docs/design/settings-page/system/tokens/colors.css")).unwrap(),
            ":root { --color-accent: #2563eb; }\n"
        );
        let (pinned, side) = both();
        let left: Vec<&String> = pinned.keys().chain(side.keys()).filter(|p| p.starts_with('.') || p.contains("/.")).collect();
        assert_eq!(left, Vec::<&String>::new(), "temporary folders left behind");
    }

    /// X65: an update of a session design's system stopped after both
    /// copies are in place but before its anchor is recorded, as a crash
    /// would stop it, still lists the cards that changed since the anchor
    /// recorded when it is run again, and leaves nothing of its own behind,
    /// least of all in the design's committed folder.
    #[test]
    fn a_session_designs_system_update_stopped_before_its_anchor_lists_the_changed_cards_when_run_again() {
        let (home, store) = store_with_synced_system();
        let worktree = tempfile::tempdir().unwrap();
        let at = store
            .create_session_design("w1", "moonlet-desktop", "s1", worktree.path(), "docs/design", "Settings page", "b", 1)
            .unwrap();
        let system = home.path().join("design/library/systems/moonlet-desktop");
        std::fs::write(
            system.join("components/buttons/button/button.html"),
            "<!-- @dsCard group=\"Buttons\" -->\n<button class=\"btn\">Run tests</button>\n",
        )
        .unwrap();
        std::fs::write(system.join("_ds_sync.json"), "{\"cards\":{\"components/buttons/button/button.html\":{}}}\n").unwrap();
        let toml = worktree.path().join("docs/design/settings-page/design.toml");
        let recorded = std::fs::read_to_string(&toml).unwrap();
        // The process stops as it writes design.toml.
        fsx::BEFORE_WRITE.set(Some(Box::new(move |p| if p == toml { panic!("stopped") } else { Ok(()) })));
        let stopped = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| store.update_session_system(&at, "w1")));
        fsx::BEFORE_WRITE.set(None);
        assert!(stopped.is_err(), "the update was stopped");
        assert_eq!(std::fs::read_to_string(worktree.path().join("docs/design/settings-page/design.toml")).unwrap(), recorded);
        let updated = store.update_session_system(&at, "w1").unwrap();
        assert_eq!(
            updated.cards,
            vec![DesignCardChange { path: "components/buttons/button/button.html".into(), change: CardChange::Changed }]
        );
        assert!(!store.session_system_updated(&at, "w1").unwrap());
        let hidden = |dir: &Path| -> Vec<String> {
            let mut out: Vec<String> = std::fs::read_dir(dir).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.starts_with('.')).collect();
            out.sort();
            out
        };
        assert_eq!(hidden(&worktree.path().join("docs/design/settings-page")), Vec::<String>::new());
        assert_eq!(hidden(&worktree.path().join(".moonlet/design/settings-page")), Vec::<String>::new());
    }

    /// X65: where the filesystem cannot swap two folders in one step, an
    /// Update moves each copy in place aside and the new one in, two renames,
    /// and still lists the cards that changed, leaving nothing of its own.
    #[test]
    fn a_session_designs_system_update_where_folders_cannot_be_swapped_still_replaces_both_copies() {
        let (home, store) = store_with_synced_system();
        let worktree = tempfile::tempdir().unwrap();
        let at = store
            .create_session_design("w1", "moonlet-desktop", "s1", worktree.path(), "docs/design", "Settings page", "b", 1)
            .unwrap();
        let system = home.path().join("design/library/systems/moonlet-desktop");
        std::fs::write(system.join("tokens/colors.css"), ":root { --color-accent: #2563eb; }\n").unwrap();
        std::fs::write(
            system.join("components/buttons/button/button.html"),
            "<!-- @dsCard group=\"Buttons\" -->\n<button class=\"btn\">Run tests</button>\n",
        )
        .unwrap();
        std::fs::write(system.join("_ds_sync.json"), "{\"cards\":{\"components/buttons/button/button.html\":{}}}\n").unwrap();
        fsx::NO_SWAP.set(true);
        let updated = store.update_session_system(&at, "w1");
        fsx::NO_SWAP.set(false);
        assert_eq!(
            updated.map(|u| u.cards).map_err(|e| e.to_string()),
            Ok(vec![DesignCardChange { path: "components/buttons/button/button.html".into(), change: CardChange::Changed }])
        );
        assert!(!store.session_system_updated(&at, "w1").unwrap());
        for copy in ["docs/design/settings-page/system/tokens/colors.css", ".moonlet/design/settings-page/system/tokens/colors.css"] {
            assert_eq!(std::fs::read_to_string(worktree.path().join(copy)).unwrap(), ":root { --color-accent: #2563eb; }\n", "{copy}");
        }
        let hidden: Vec<String> = std::fs::read_dir(worktree.path().join(".moonlet/design/settings-page"))
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n.starts_with('.'))
            .collect();
        assert_eq!(hidden, Vec::<String>::new());
    }

    /// X65: where folders cannot be swapped, an Update stopped between its
    /// two renames of the agent's copy, and then a retry that fails, leave
    /// both copies whole, as the recorded anchor names them; the next
    /// Update still lists the changed cards.
    #[test]
    fn a_session_designs_system_update_stopped_between_its_renames_then_failing_again_leaves_both_copies_whole() {
        let (home, store) = store_with_synced_system();
        let worktree = tempfile::tempdir().unwrap();
        let at = store
            .create_session_design("w1", "moonlet-desktop", "s1", worktree.path(), "docs/design", "Settings page", "b", 1)
            .unwrap();
        let (pinned, side) = (worktree.path().join("docs/design/settings-page/system"), worktree.path().join(".moonlet/design/settings-page/system"));
        let before = (files(&pinned), files(&side));
        let system = home.path().join("design/library/systems/moonlet-desktop");
        std::fs::write(system.join("tokens/colors.css"), ":root { --color-accent: #2563eb; }\n").unwrap();
        std::fs::write(
            system.join("components/buttons/button/button.html"),
            "<!-- @dsCard group=\"Buttons\" -->\n<button class=\"btn\">Run tests</button>\n",
        )
        .unwrap();
        std::fs::write(system.join("_ds_sync.json"), "{\"cards\":{\"components/buttons/button/button.html\":{}}}\n").unwrap();
        // No swap: the process stops as the new agent's copy is moved in.
        let stop_at = side.clone();
        fsx::NO_SWAP.set(true);
        fsx::BEFORE_WRITE.set(Some(Box::new(move |p| if p == stop_at { panic!("stopped") } else { Ok(()) })));
        let stopped = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| store.update_session_system(&at, "w1")));
        fsx::BEFORE_WRITE.set(None);
        fsx::NO_SWAP.set(false);
        assert!(stopped.is_err(), "the update was stopped");
        // Run again, it fails as it records the anchor.
        let toml = worktree.path().join("docs/design/settings-page/design.toml");
        fsx::BEFORE_WRITE.set(Some(Box::new(move |p| if p == toml { bail!("disk full") } else { Ok(()) })));
        let failed = store.update_session_system(&at, "w1");
        fsx::BEFORE_WRITE.set(None);
        assert_eq!(failed.map(|u| u.cards).map_err(|e| e.to_string()), Err("disk full".to_string()));
        assert!((files(&pinned), files(&side)) == before, "a copy is not the one the recorded anchor names: {:?}", (files(&pinned).len(), files(&side).len()));
        let updated = store.update_session_system(&at, "w1").unwrap();
        assert_eq!(
            updated.cards,
            vec![DesignCardChange { path: "components/buttons/button/button.html".into(), change: CardChange::Changed }]
        );
        let hidden: Vec<String> = std::fs::read_dir(worktree.path().join(".moonlet/design/settings-page"))
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n.starts_with('.'))
            .collect();
        assert_eq!(hidden, Vec::<String>::new());
    }

    #[test]
    fn a_session_designs_pages_comments_history_check_and_kit_are_read_and_written_in_its_worktree()
    {
        use super::super::history::Take;
        use moonlet_proto::types::CommentChange;
        let (_home, store) = store_with_synced_system();
        let worktree = tempfile::tempdir().unwrap();
        let at = store
            .create_session_design(
                "w1",
                "moonlet-desktop",
                "s1",
                worktree.path(),
                "docs/design",
                "Settings page",
                "",
                1,
            )
            .unwrap();
        let dir = worktree.path().join("docs/design/settings-page");
        let side = worktree.path().join(".moonlet/design/settings-page");
        let page = "<!doctype html>\n<link rel=\"stylesheet\" href=\"../system/styles.css\">\n<body data-mid=\"m1\"><button class=\"btn\" data-mid=\"m2\">Run</button></body>\n";
        std::fs::write(
            dir.join("pages/index.html"),
            "<body data-mid=\"m1\"></body>\n",
        )
        .unwrap();
        let read = store.page(&at, "index", false).unwrap();
        store.write_page(&at, "index", page, &read.version).unwrap();
        assert_eq!(
            std::fs::read_to_string(dir.join("pages/index.html")).unwrap(),
            page
        );
        // A page links its own pinned copy of the styles.
        assert_eq!(store.check_design(&at, false).unwrap(), vec![]);
        store
            .put_comment(
                &at,
                &CommentChange::New {
                    page: "index".into(),
                    mid: "m2".into(),
                    tag: "button".into(),
                    text: "Run".into(),
                    comment: "Say Run tests".into(),
                },
                5,
            )
            .unwrap();
        let comments = std::fs::read_to_string(side.join("comments.json")).unwrap();
        assert!(
            comments.contains("\"comment\": \"Say Run tests\""),
            "{comments}"
        );
        assert_eq!(store.design(&at).unwrap().open_comments, 1);
        store.take_snapshot(&at, Take::AgentTurn, 9).unwrap();
        assert_eq!(
            std::fs::read_to_string(side.join("history/1/pages/index.html")).unwrap(),
            page
        );
        assert_eq!(
            store.history(&at).unwrap()[0].summary,
            "Wrote index.html · 1 page"
        );
        // Its tokens and snippets come from its own copy of the system.
        let kit = store.design_kit(&at).unwrap();
        assert_eq!(
            (
                kit.system.as_str(),
                kit.tokens[0].name.as_str(),
                kit.tokens[0].value.as_str()
            ),
            ("moonlet-desktop", "--color-accent", "#3b82f6")
        );
    }

    #[test]
    fn a_workspace_design_copied_into_a_session_keeps_the_pages_chosen_linked_to_its_pinned_styles_and_records_the_session()
     {
        let (home, store) = store_with_synced_system();
        store
            .create_design("w1", "Settings page", "moonlet-desktop", "A left nav", 1)
            .unwrap();
        let from = store.workspace_design("w1", "settings-page").unwrap();
        store.set_design_viewport(&from, "390x844").unwrap();
        let design = home.path().join("design/w1/designs/settings-page");
        let page = |text: &str| {
            format!(
                "<!doctype html>\n<link rel=\"stylesheet\" href=\"../../../systems/moonlet-desktop/styles.css\">\n<body data-mid=\"m1\">{text}</body>\n"
            )
        };
        for (name, text) in [("index", "rows"), ("git-a", "cards"), ("git-b", "compact")] {
            std::fs::write(design.join(format!("pages/{name}.html")), page(text)).unwrap();
        }
        std::fs::write(design.join("assets/logo.svg"), "<svg></svg>\n").unwrap();
        let mut toml = std::fs::read_to_string(design.join("design.toml")).unwrap();
        toml.push_str("\n[pages.git-a]\nlabel = \"cards\"\n\n[pages.git-b]\nlabel = \"compact\"\n");
        std::fs::write(design.join("design.toml"), toml).unwrap();

        let worktree = tempfile::tempdir().unwrap();
        let at = store
            .copy_to_session(
                &from,
                &["index".into(), "git-a".into()],
                "s1",
                worktree.path(),
                "docs/design",
                1_761_300_000_000,
            )
            .unwrap();
        let dir = worktree.path().join("docs/design/settings-page");
        assert_eq!(at.folder(), dir);
        assert_eq!(
            files(&dir.join("pages")),
            BTreeMap::from([
                (
                    "git-a.html".to_string(),
                    "<!doctype html>\n<link rel=\"stylesheet\" href=\"../system/styles.css\">\n<body data-mid=\"m1\">cards</body>\n".to_string()
                ),
                (
                    "index.html".to_string(),
                    "<!doctype html>\n<link rel=\"stylesheet\" href=\"../system/styles.css\">\n<body data-mid=\"m1\">rows</body>\n".to_string()
                ),
            ])
        );
        assert_eq!(
            std::fs::read_to_string(dir.join("assets/logo.svg")).unwrap(),
            "<svg></svg>\n"
        );
        assert_eq!(
            std::fs::read_to_string(dir.join("design.toml")).unwrap(),
            "name = \"Settings page\"
system = \"moonlet-desktop\"
anchor = \"6f55dcc238ccfc8725b622913747cf8242355fe9bac58983b1541ddc901df4a4\"
brief = \"A left nav\"
viewport = \"390x844\"
created_at = 1761300000000

[pages.git-a]
label = \"cards\"
"
        );
        assert!(dir.join("system/styles.css").is_file());
        assert!(
            worktree
                .path()
                .join(".moonlet/design/settings-page/system/README.md")
                .is_file()
        );
        // The workspace design records the session it is built in, once
        // that session is saved.
        assert_eq!(store.design_config(&from).unwrap().session, None);
        store.record_build(&from, "s1").unwrap();
        assert_eq!(
            store.design_config(&from).unwrap().session.as_deref(),
            Some("s1")
        );
        // A page it does not have is refused, and nothing is made.
        let other = tempfile::tempdir().unwrap();
        assert!(
            store
                .copy_to_session(
                    &from,
                    &["nope".into()],
                    "s2",
                    other.path(),
                    "docs/design",
                    2
                )
                .is_err()
        );
        assert!(!other.path().join("docs/design/settings-page").exists());
    }

    #[test]
    fn a_workspace_design_is_copied_into_a_session_under_its_own_slug_never_over_a_folder_the_worktree_has()
     {
        let (_home, store) = store_with_synced_system();
        store
            .create_design("w1", "Settings page", "moonlet-desktop", "b", 1)
            .unwrap();
        let from = store.workspace_design("w1", "settings-page").unwrap();
        let worktree = tempfile::tempdir().unwrap();
        // The base branch has a design of that slug already.
        let merged = worktree.path().join("docs/design/settings-page");
        std::fs::create_dir_all(&merged).unwrap();
        std::fs::write(
            merged.join("design.toml"),
            "name = \"Settings page\"\nsystem = \"moonlet-desktop\"\n",
        )
        .unwrap();
        let err = store
            .copy_to_session(&from, &[], "s1", worktree.path(), "docs/design", 2)
            .unwrap_err();
        assert_eq!(
            err.to_string(),
            "docs/design/settings-page is in the worktree already: rename the design before building it"
        );
        assert!(err.is::<DesignTaken>(), "{err:#}");
        assert_eq!(
            std::fs::read_dir(worktree.path().join("docs/design"))
                .unwrap()
                .count(),
            1,
            "a numbered copy was made beside it"
        );
        assert_eq!(
            std::fs::read_to_string(merged.join("design.toml")).unwrap(),
            "name = \"Settings page\"\nsystem = \"moonlet-desktop\"\n"
        );
        assert_eq!(store.design_config(&from).unwrap().session, None);
    }

    #[test]
    fn a_session_designs_files_are_served_from_its_worktree_its_snapshots_at_its_depth_and_never_outside()
     {
        use super::super::history::Take;
        let (_home, store) = store_with_synced_system();
        let worktree = tempfile::tempdir().unwrap();
        let wt = worktree.path().canonicalize().unwrap();
        let at = store
            .create_session_design(
                "w1",
                "moonlet-desktop",
                "s1",
                &wt,
                "docs/design",
                "Settings page",
                "",
                1,
            )
            .unwrap();
        let dir = wt.join("docs/design/settings-page");
        std::fs::write(
            dir.join("pages/index.html"),
            "<body data-mid=\"m1\"></body>\n",
        )
        .unwrap();
        store.take_snapshot(&at, Take::AgentTurn, 5).unwrap();
        let file = |rel: &str| session_file(&wt, "docs/design", rel);
        let styles = std::fs::read(dir.join("system/styles.css")).unwrap();
        assert_eq!(
            file("settings-page/pages/index.html").unwrap(),
            b"<body data-mid=\"m1\"></body>\n"
        );
        assert_eq!(file("settings-page/system/styles.css").unwrap(), styles);
        // A snapshot's page at the design's depth, and its styles link to the
        // design's pinned copy beside it.
        std::fs::write(dir.join("pages/index.html"), "<p>changed</p>\n").unwrap();
        assert_eq!(
            file("settings-page@1/pages/index.html").unwrap(),
            b"<body data-mid=\"m1\"></body>\n"
        );
        assert_eq!(file("settings-page@1/system/styles.css").unwrap(), styles);
        std::os::unix::fs::symlink("/etc/hosts", dir.join("pages/hosts.html")).unwrap();
        for bad in [
            "settings-page/../../../README.md",
            "../settings-page/pages/index.html",
            "settings-page/./pages/index.html",
            "settings-page//pages/index.html",
            "settings-page",
            "settings-page@1/snapshot.json",
            "settings-page@01/pages/index.html",
            "settings-page@x/pages/index.html",
            "settings-page/pages/hosts.html",
            "nope/pages/index.html",
        ] {
            assert!(file(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_session_designs_file_is_read_from_the_folder_it_was_found_in_never_through_a_link_swapped_in_meanwhile()
     {
        let (_home, store) = store_with_synced_system();
        let worktree = tempfile::tempdir().unwrap();
        let wt = worktree.path().canonicalize().unwrap();
        store
            .create_session_design(
                "w1",
                "moonlet-desktop",
                "s1",
                &wt,
                "docs/design",
                "Settings page",
                "",
                1,
            )
            .unwrap();
        let dir = wt.join("docs/design/settings-page");
        std::fs::write(dir.join("pages/index.html"), "<p>page</p>\n").unwrap();
        let outside = tempfile::tempdir().unwrap();
        let out = outside.path().join("settings-page");
        std::fs::create_dir_all(out.join("pages")).unwrap();
        std::fs::write(out.join("pages/index.html"), "secret\n").unwrap();
        // The design's folder swapped for a link out once it was found, as
        // its writable worktree lets any process do.
        let (from, to) = (dir.clone(), out.clone());
        super::fsx::FOLDER_OPENED.with(|h| {
            *h.borrow_mut() = Some(Box::new(move || {
                std::fs::rename(&from, from.with_file_name("old")).unwrap();
                std::os::unix::fs::symlink(&to, &from).unwrap();
            }))
        });
        assert_eq!(
            session_file(&wt, "docs/design", "settings-page/pages/index.html").unwrap(),
            b"<p>page</p>\n"
        );
        // The link, there now, is never followed.
        assert!(session_file(&wt, "docs/design", "settings-page/pages/index.html").is_err());
    }

    #[test]
    fn a_session_designs_built_screenshots_are_served_from_its_moonlet_folder_and_nothing_else_there()
     {
        let (_home, store) = store_with_synced_system();
        let worktree = tempfile::tempdir().unwrap();
        let wt = worktree.path().canonicalize().unwrap();
        store
            .create_session_design(
                "w1",
                "moonlet-desktop",
                "s1",
                &wt,
                "docs/design",
                "Settings page",
                "",
                1,
            )
            .unwrap();
        let built = wt.join(".moonlet/design/settings-page/built");
        std::fs::create_dir_all(built.join("old")).unwrap();
        std::fs::write(built.join("index.png"), b"\x89PNG").unwrap();
        std::fs::write(built.join("old/index.png"), b"\x89PNG").unwrap();
        let file = |rel: &str| session_file(&wt, "docs/design", rel);
        assert_eq!(file("settings-page@built/index.png").unwrap(), b"\x89PNG");
        for bad in [
            "settings-page@built/git-a.png",
            "settings-page@built/old/index.png",
            "settings-page@built/../comments.json",
            "settings-page@built/index.html",
            "settings-page@built",
            "nope@built/index.png",
        ] {
            assert!(file(bad).is_err(), "{bad}");
        }
        // The folder the agent saves them in, made a link, serves nothing.
        std::fs::remove_dir_all(&built).unwrap();
        let outside = tempfile::tempdir().unwrap();
        std::fs::write(outside.path().join("index.png"), b"\x89PNG").unwrap();
        std::os::unix::fs::symlink(outside.path(), &built).unwrap();
        assert!(file("settings-page@built/index.png").is_err());
    }

    #[test]
    fn a_session_designs_file_is_never_served_through_a_linked_design_folder_design_or_snapshot() {
        let (_home, store) = store_with_synced_system();
        let worktree = tempfile::tempdir().unwrap();
        let wt = worktree.path().canonicalize().unwrap();
        store
            .create_session_design(
                "w1",
                "moonlet-desktop",
                "s1",
                &wt,
                "docs/design",
                "Settings page",
                "",
                1,
            )
            .unwrap();
        // A design outside the worktree, with a page and a snapshot's page.
        let outside = tempfile::tempdir().unwrap();
        let out = outside.path().canonicalize().unwrap();
        for dir in ["settings-page/pages", "evil/pages", "snapshot/pages"] {
            std::fs::create_dir_all(out.join(dir)).unwrap();
            std::fs::write(out.join(dir).join("index.html"), "<p>outside</p>\n").unwrap();
        }
        for design in ["settings-page", "evil"] {
            std::fs::write(
                out.join(design).join("design.toml"),
                "name = \"x\"\nsystem = \"moonlet-desktop\"\n",
            )
            .unwrap();
        }
        // The design folder a link out, as `[design] dir = "linked"` names it.
        std::os::unix::fs::symlink(&out, wt.join("linked")).unwrap();
        // A design that is a link out.
        std::os::unix::fs::symlink(out.join("evil"), wt.join("docs/design/evil")).unwrap();
        // A snapshot's folder that is a link out.
        std::os::unix::fs::symlink(
            out.join("snapshot"),
            wt.join(".moonlet/design/settings-page/history/7"),
        )
        .unwrap();
        let served: Vec<String> = [
            ("linked", "settings-page/pages/index.html"),
            ("docs/design", "evil/pages/index.html"),
            ("docs/design", "settings-page@7/pages/index.html"),
        ]
        .into_iter()
        .filter(|(folder, rel)| session_file(&wt, folder, rel).is_ok())
        .map(|(folder, rel)| format!("{folder}/{rel}"))
        .collect();
        assert_eq!(served, Vec::<String>::new());
    }

    #[test]
    fn a_session_designs_file_is_served_only_from_a_folder_with_a_design_toml_of_its_own() {
        let (_home, store) = store_with_synced_system();
        let worktree = tempfile::tempdir().unwrap();
        let wt = worktree.path().canonicalize().unwrap();
        store
            .create_session_design(
                "w1",
                "moonlet-desktop",
                "s1",
                &wt,
                "docs/design",
                "Settings page",
                "",
                1,
            )
            .unwrap();
        std::fs::write(
            wt.join("docs/design/settings-page/pages/index.html"),
            "<p>design</p>\n",
        )
        .unwrap();
        // Folders beside the designs that are none: no design.toml, or one
        // that is a link to another design's.
        for dir in [
            "docs/design/notes/pages",
            "docs/design/linked/pages",
            ".moonlet/design/notes/history/1/pages",
        ] {
            std::fs::create_dir_all(wt.join(dir)).unwrap();
            std::fs::write(wt.join(dir).join("index.html"), "<p>no design</p>\n").unwrap();
        }
        std::os::unix::fs::symlink(
            wt.join("docs/design/settings-page/design.toml"),
            wt.join("docs/design/linked/design.toml"),
        )
        .unwrap();
        assert!(session_file(&wt, "docs/design", "settings-page/pages/index.html").is_ok());
        let served: Vec<&str> = [
            "notes/pages/index.html",
            "linked/pages/index.html",
            "notes@1/pages/index.html",
        ]
        .into_iter()
        .filter(|rel| session_file(&wt, "docs/design", rel).is_ok())
        .collect();
        assert_eq!(served, Vec::<&str>::new());
    }
}
