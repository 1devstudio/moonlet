//! The team folder of a workspace (X127 Step 2): the folder kind `team`,
//! which carries the workspace's `TEAM.md` and each of its teammates'
//! folders between the account's Macs. A teammate's folder is a Claude
//! chat's working folder, so what goes is an allow list of paths, never a
//! list of agent files kept out: a file not on it stays on its host and is
//! listed as not synced.

/// Whether `path`, in a workspace's team folder, is a file the folder
/// carries: the allow list, by its shape alone.
///
/// - `TEAM.md`, `history/<day>/TEAM.md` and `conflicts/<16 hex>.md`, in
///   the workspace's shared folder;
/// - per teammate `<id>/`: `memory/MEMORY.md`, `memory/log/<day>.md`,
///   `memory/notes/<name>`, `memory/history/<day>/MEMORY.md`,
///   `notes/<name>`, `plans/<name>` and `conflicts/<16 hex>.md`.
///
/// Every fixed part is exact, letter case included. `<id>` is a teammate
/// id, never `history` or `conflicts`; `<name>` is a [plain
/// name](is_plain_name).
pub fn is_team_path(path: &str) -> bool {
    let parts: Vec<&str> = path.split('/').collect();
    match parts.as_slice() {
        ["TEAM.md"] => true,
        ["history", day, "TEAM.md"] => crate::team_memory::is_day(day),
        ["conflicts", copy] => is_copy(copy),
        ["gone", id] => is_teammate_part(id),
        [id, rest @ ..] if is_teammate_part(id) => match rest {
            ["memory", "MEMORY.md"] => true,
            ["memory", "log", log] => log.strip_suffix(".md").is_some_and(crate::team_memory::is_day),
            ["memory", "notes", name] | ["notes", name] | ["plans", name] => is_plain_name(name),
            ["memory", "history", day, "MEMORY.md"] => crate::team_memory::is_day(day),
            ["conflicts", copy] => is_copy(copy),
            _ => false,
        },
        _ => false,
    }
}

/// Whether `name` is a name a teammate's notes and plans may sync under:
/// ASCII letters, digits, `_` and `-` first, then those, `.` and spaces, at
/// most 64 bytes, ending `.md` or `.txt`, and no file an agent reads its
/// rules from in any letter case. Only ASCII, so no two Unicode forms of
/// one name can differ: a name with any other character stays on its host.
pub fn is_plain_name(name: &str) -> bool {
    let b = name.as_bytes();
    let first = b.first().is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'_' || *c == b'-');
    let rest = b.iter().all(|c| c.is_ascii_alphanumeric() || b"._ -".contains(c));
    let text = name.ends_with(".md") || name.ends_with(".txt");
    let agent_file = crate::team::AGENT_FILES.iter().chain(&crate::team::OTHER_AGENT_FILES).any(|f| f.eq_ignore_ascii_case(name));
    b.len() <= 64 && first && rest && text && !agent_file
}

/// Whether `part`, the first part of a path in the team folder, names a
/// teammate's folder: a teammate id, but never a name the shared folder's
/// own files use.
fn is_teammate_part(part: &str) -> bool {
    crate::team::is_team_id(part) && !["history", "conflicts", "gone"].contains(&part)
}

/// The path that says, in the central host's head, that teammate `id` was
/// let go (X127): `gone/<id>`. The central host alone writes it, and no
/// host writes it to disk. A member that takes a head holding it keeps the
/// teammate's files on its disk, though its own log has not heard of the
/// let-go yet.
pub fn gone_path(id: &str) -> Option<String> {
    is_teammate_part(id).then(|| format!("gone/{id}"))
}

/// Whether `path` is a [`gone_path`].
fn is_gone(path: &str) -> bool {
    path.strip_prefix("gone/").is_some_and(is_teammate_part)
}

/// Whether `name` is a copy set aside's: `<16 hex>.md`.
fn is_copy(name: &str) -> bool {
    crate::synced_folder::is_set_aside(&format!("conflicts/{name}"))
}

/// The teammate whose folder `path` is in; none for the shared folder's
/// files.
pub fn teammate_of(path: &str) -> Option<&str> {
    path.split_once('/').map(|(id, _)| id).filter(|id| is_teammate_part(id))
}

/// Whether `path` is a file of the team folder that this host knows, its
/// teammates being `ids`: a file of the [allow list](is_team_path), of the
/// shared folder or of one of them.
pub fn is_known_team_file(path: &str, ids: &[String]) -> bool {
    is_team_path(path) && teammate_of(path).is_none_or(|id| ids.iter().any(|i| i == id))
}

/// The folder, ending in `/`, whose `conflicts/` keeps a lost version of
/// `path`: the teammate's own, so it reads it from its folder, or the
/// shared folder's for `TEAM.md` (the user's answer 3, 2026-12-20).
pub fn aside_dir(path: &str) -> &str {
    match teammate_of(path) {
        Some(id) => &path[..id.len() + 1],
        None => "",
    }
}

/// What the folder that keeps `path`'s copies set aside is called in its
/// marker line: a teammate's file's own folder, or for `TEAM.md` the team
/// folder's shared one.
pub fn called(path: &str) -> &'static str {
    match teammate_of(path) {
        Some(_) => "this teammate's folder",
        None => "the team folder",
    }
}

/// Who may write a new version of `path` (X127): the history only the
/// central host; `TEAM.md`, a teammate's `MEMORY.md` and the copies set
/// aside every member; the rest of a teammate's folder only its home.
pub fn writer(path: &str) -> crate::synced_store::Writer<'_> {
    use crate::synced_store::Writer;
    let parts: Vec<&str> = path.split('/').collect();
    match parts.as_slice() {
        ["TEAM.md"] | ["conflicts", _] => Writer::Any,
        [id, "memory", "MEMORY.md"] | [id, "conflicts", _] if is_teammate_part(id) => Writer::Any,
        [id, "memory", "history", ..] if is_teammate_part(id) => Writer::Central,
        [id, _, ..] if is_teammate_part(id) => Writer::Home(teammate_of(path).unwrap_or_default()),
        // The history, and anything off the list.
        _ => Writer::Central,
    }
}

/// How many days of a teammate's day logs sync (the user's answer 4,
/// 2026-12-20): an older log stays on its host, listed as not synced.
pub const LOG_DAYS: u64 = 90;

/// The day log `path` is of, when it is one: `<id>/memory/log/<day>.md`.
fn log_day(path: &str) -> Option<&str> {
    let parts: Vec<&str> = path.split('/').collect();
    match parts.as_slice() {
        [id, "memory", "log", log] if is_teammate_part(id) => log.strip_suffix(".md").filter(|d| crate::team_memory::is_day(d)),
        _ => None,
    }
}

/// Whether `path` is a teammate's day log, `<id>/memory/log/<day>.md`:
/// met on two hosts at once, it keeps the lines of both (X127). A line
/// removed on one host comes back from the other, so a secret written
/// into a log goes only with a purge.
pub fn is_day_log(path: &str) -> bool {
    log_day(path).is_some()
}

/// How many whole days before `now_ms` day `day` began, in UTC.
fn age_days(day: &str, now_ms: u64) -> Option<u64> {
    const DAY_MS: u64 = 86_400_000;
    // Its start anywhere is its midnight at UTC+14.
    let start = crate::synced_folder::day_start_ms(day)? + 14 * 3_600_000;
    Some(now_ms.saturating_sub(start) / DAY_MS)
}

/// Whether `path` is synced at `now_ms`: every file of the list but a day
/// log older than [`LOG_DAYS`].
pub fn in_window(path: &str, now_ms: u64) -> bool {
    log_day(path).is_none_or(|day| age_days(day, now_ms).is_some_and(|age| age <= LOG_DAYS))
}

/// Whether the central host drops `path` from its head at `now_ms`: a day
/// log a day past the window, so a host whose clock is a little behind
/// does not offer it again.
pub fn expired(path: &str, now_ms: u64) -> bool {
    log_day(path).is_some_and(|day| age_days(day, now_ms).is_none_or(|age| age > LOG_DAYS + 1))
}

/// Whether a change at `rel`, a path under the team folder
/// `~/.moonlet/team`, can change what a team folder round sends (X127): a
/// file or folder of a workspace's shared `TEAM.md` or history, or of a
/// teammate's memory, notes, plans or copies set aside, never a dot name
/// such as `.DS_Store` or an editor's.
pub fn touches(rel: &str) -> bool {
    let parts: Vec<&str> = rel.split('/').collect();
    let named = parts.iter().all(|p| !p.is_empty() && !p.starts_with('.') || *p == ".shared");
    let at = match parts.as_slice() {
        [".shared", ws, "TEAM.md"] | [".shared", ws, "history", ..] | [".shared", ws, "conflicts", ..] => !ws.starts_with('.'),
        [id, "memory" | "notes" | "plans" | "conflicts", ..] => is_teammate_part(id),
        _ => false,
    };
    named && at
}

/// Whether `e` says that nothing is there, not that it cannot be looked at.
fn missing(e: &std::io::Error) -> bool {
    matches!(e.kind(), std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory)
}

/// The most entries a teammate's folder is walked for: as the wiki's.
const MOST_ENTRIES: usize = 5_000;

/// The most texts of one file `sync-leftovers` keeps.
const MOST_LEFTOVERS: usize = 1_000;

/// The names of the team folder this host holds back from its offer
/// (X127): of `names`, every one whose ASCII lower case another shares,
/// such as `notes/Plan.md` and `notes/plan.md`. The central host refuses
/// an offer holding both, and either may be taken for the other, so
/// neither goes; both stay on disk untouched, listed as not synced. A
/// Mac's default disk cannot hold both names, so the hold-back is tested
/// only through this function.
pub fn case_pairs<'a>(names: impl IntoIterator<Item = &'a str>) -> std::collections::BTreeSet<String> {
    let mut by_lower: std::collections::BTreeMap<String, Vec<&str>> = std::collections::BTreeMap::new();
    for name in names {
        by_lower.entry(name.to_ascii_lowercase()).or_default().push(name);
    }
    by_lower.into_values().filter(|same| same.len() > 1).flatten().map(str::to_string).collect()
}

/// A workspace's team folder on this host (X127): its shared files in
/// `root/.shared/<workspace>/`, and each teammate's in `root/<id>/`, the
/// team folder `root` being `~/.moonlet/team`. `ids` are the workspace's
/// teammates this host lists; `now_ms` says which day logs sync.
pub struct TeamDisk<'a> {
    pub root: &'a std::path::Path,
    pub workspace: &'a str,
    pub ids: &'a [String],
    pub now_ms: u64,
    /// The [names held back](case_pairs) for their letter case, read once.
    case_pairs: std::sync::OnceLock<std::collections::BTreeSet<String>>,
}

impl<'a> TeamDisk<'a> {
    pub fn new(root: &'a std::path::Path, workspace: &'a str, ids: &'a [String], now_ms: u64) -> Self {
        TeamDisk { root, workspace, ids, now_ms, case_pairs: std::sync::OnceLock::new() }
    }

    /// Whether `path` is held back as one of two names one letter case
    /// apart on this host's disk ([`case_pairs`]).
    fn held_for_case(&self, path: &str) -> bool {
        // A folder that cannot be listed fails the round as its files are read.
        self.case_pairs.get_or_init(|| case_pairs(self.candidates().unwrap_or_default().iter().map(String::as_str))).contains(path)
    }

    /// Where file `path` of the folder is, below the team folder.
    fn rel(&self, path: &str) -> String {
        match teammate_of(path) {
            Some(_) => path.to_string(),
            None => format!(".shared/{}/{path}", self.workspace),
        }
    }

    /// Whether what is at `path` on disk may sync: nothing yet, or a file
    /// with no link on the way, no executable bit, at most a page's size
    /// with its marker lines.
    fn fits(&self, path: &str) -> bool {
        use std::os::unix::fs::PermissionsExt;
        let Ok(at) = crate::team_memory::confined(self.root, &self.rel(path)) else { return false };
        match std::fs::symlink_metadata(at) {
            Err(e) => missing(&e),
            Ok(m) => m.is_file() && m.permissions().mode() & 0o111 == 0 && m.len() <= crate::synced_store::BLOB_CAP + crate::synced_store::MARK_ROOM,
        }
    }

    /// The names in folder `rel` below the team folder, when it is a real
    /// folder. One that cannot be listed, or not whole, is an error: a file
    /// missing from the list would be taken for deleted.
    fn names(&self, rel: &str) -> anyhow::Result<Vec<String>> {
        let unlisted = |e: std::io::Error| anyhow::Error::new(e).context("a folder of the team folder cannot be listed");
        let Ok(dir) = crate::team_memory::confined(self.root, rel) else { return Ok(Vec::new()) };
        let entries = match std::fs::symlink_metadata(&dir).and_then(|m| if m.is_dir() { std::fs::read_dir(&dir).map(Some) } else { Ok(None) }) {
            Ok(entries) => entries,
            Err(e) if missing(&e) => None,
            Err(e) => return Err(unlisted(e)),
        };
        let names = entries.into_iter().flatten().take(MOST_ENTRIES + 1).map(|e| e.map(|e| e.file_name())).collect::<std::io::Result<Vec<_>>>().map_err(unlisted)?;
        if names.len() > MOST_ENTRIES {
            anyhow::bail!("a folder of the team folder holds more than {MOST_ENTRIES} entries");
        }
        Ok(names.iter().filter_map(|n| n.to_str().map(str::to_string)).collect())
    }

    /// Whether no file is at `rel` below the team folder: nothing, a link,
    /// or a folder.
    fn is_no_file(&self, rel: &str) -> bool {
        let Ok(at) = crate::team_memory::confined(self.root, rel) else { return true };
        std::fs::symlink_metadata(at).map_or_else(|e| missing(&e), |m| !m.is_file())
    }

    /// Every path of the allow list there is something at on this host,
    /// known or not: the shared files and each listed teammate's.
    fn candidates(&self) -> anyhow::Result<Vec<String>> {
        let shared = format!(".shared/{}", self.workspace);
        let mut out = vec!["TEAM.md".to_string()];
        out.extend(self.names(&format!("{shared}/history"))?.into_iter().map(|d| format!("history/{d}/TEAM.md")));
        out.extend(self.names(&format!("{shared}/conflicts"))?.into_iter().map(|n| format!("conflicts/{n}")));
        for id in self.ids.iter().filter(|id| is_teammate_part(id)) {
            out.push(format!("{id}/memory/MEMORY.md"));
            for folder in ["memory/log", "memory/notes", "notes", "plans", "conflicts"] {
                out.extend(self.names(&format!("{id}/{folder}"))?.into_iter().map(|n| format!("{id}/{folder}/{n}")));
            }
            out.extend(self.names(&format!("{id}/memory/history"))?.into_iter().map(|d| format!("{id}/memory/history/{d}/MEMORY.md")));
        }
        out.retain(|p| is_team_path(p));
        Ok(out)
    }
}

impl crate::synced_disk::FolderDisk for TeamDisk<'_> {
    fn keys(&self) -> &[String] {
        self.ids
    }

    fn knows(&self, path: &str) -> bool {
        is_known_team_file(path, self.ids) && !is_gone(path) && in_window(path, self.now_ms) && self.fits(path) && !self.held_for_case(path)
    }

    fn kept_back(&self, path: &str) -> bool {
        is_team_path(path) && (!in_window(path, self.now_ms) || is_gone(path))
    }

    fn files(&self, same: &dyn Fn(&str, crate::team_memory::PageStat) -> bool) -> anyhow::Result<std::collections::BTreeMap<String, (crate::team_memory::PageStat, Option<Vec<u8>>)>> {
        use crate::synced_store::{BLOB_CAP, MARK_ROOM, TEAM};
        use std::io::Read;
        let paths: Vec<String> = self.candidates()?.into_iter().filter(|p| self.knows(p)).collect();
        if paths.len() > TEAM.shape.max_files {
            anyhow::bail!("the team folder holds more than {} files", TEAM.shape.max_files);
        }
        let (mut out, mut total) = (std::collections::BTreeMap::new(), 0u64);
        for path in paths {
            let rel = self.rel(&path);
            let stat = crate::team_memory::confined(self.root, &rel).ok().and_then(|f| std::fs::symlink_metadata(f).ok()).filter(|m| m.is_file()).map(|m| crate::team_memory::page_stat(&m));
            let (stat, bytes) = match stat.filter(|s| same(&path, *s)) {
                Some(stat) => (stat, None),
                None => {
                    let f = match crate::team_memory::open_file(self.root, &rel) {
                        Ok((f, _)) => f,
                        // Gone, or made a link since it was looked at: not
                        // read, and so not offered this round.
                        Err(_) if self.is_no_file(&rel) => continue,
                        Err(_) => anyhow::bail!("a file of the team folder cannot be read"),
                    };
                    let stat = crate::team_memory::page_stat(&f.metadata()?);
                    let mut bytes = Vec::new();
                    f.take(BLOB_CAP + MARK_ROOM + 1).read_to_end(&mut bytes)?;
                    if bytes.len() as u64 > BLOB_CAP + MARK_ROOM {
                        continue;
                    }
                    (stat, Some(bytes))
                }
            };
            total += bytes.as_ref().map_or(stat.0, |b| b.len() as u64);
            if total > TEAM.content_cap {
                anyhow::bail!("the team folder is past 64 MiB");
            }
            out.insert(path, (stat, bytes));
        }
        Ok(out)
    }

    fn bytes(&self, path: &str) -> Option<Vec<u8>> {
        use std::io::Read;
        if !is_known_team_file(path, self.ids) {
            return None;
        }
        let (f, _) = crate::team_memory::open_file(self.root, &self.rel(path)).ok()?;
        let most = crate::synced_store::BLOB_CAP + crate::synced_store::MARK_ROOM;
        let mut bytes = Vec::new();
        f.take(most + 1).read_to_end(&mut bytes).ok()?;
        (bytes.len() as u64 <= most).then_some(bytes)
    }

    fn put(&self, path: &str, bytes: &[u8]) -> anyhow::Result<()> {
        // Checked again on the host that writes it (X127).
        if !self.knows(path) {
            anyhow::bail!("not a file of the team folder");
        }
        crate::team_memory::write_bytes(self.root, &self.rel(path), bytes, 0o600).map_err(|_| anyhow::anyhow!("a file of the team folder cannot be written"))
    }

    fn remove(&self, path: &str) -> anyhow::Result<()> {
        let refused = || anyhow::anyhow!("a file of the team folder cannot be removed");
        if !is_team_path(path) {
            return Err(refused());
        }
        let file = crate::team_memory::confined(self.root, &self.rel(path)).map_err(|_| refused())?;
        // On a disk that ignores letter case, another spelling's file.
        if std::fs::canonicalize(&file).is_ok_and(|there| there.file_name() != file.file_name()) {
            return Ok(());
        }
        match std::fs::symlink_metadata(&file) {
            Ok(m) if m.is_file() => std::fs::remove_file(&file).map_err(|_| refused()),
            Err(e) if !missing(&e) => Err(refused()),
            _ => Ok(()),
        }
    }

    fn by_shape(&self) -> anyhow::Result<Vec<String>> {
        self.candidates()
    }

    fn changed_ms(&self, path: &str) -> Option<u64> {
        let file = crate::team_memory::confined(self.root, &self.rel(path)).ok()?;
        let meta = std::fs::symlink_metadata(file).ok().filter(|m| m.is_file())?;
        Some(u64::try_from(crate::team_memory::page_stat(&meta).1 / 1_000_000).unwrap_or(0))
    }

    fn hold_days(&self) -> anyhow::Result<Option<crate::team_memory::HeldDays>> {
        anyhow::bail!("a team folder keeps no days' copies")
    }

    fn forget(&self, _gone: &[String]) -> anyhow::Result<()> {
        Ok(())
    }

    /// In `sync-leftovers/` of the teammate's folder, or of the shared
    /// folder for the history, which no sync carries (the user's answer 5,
    /// 2026-12-20). A text an earlier move kept of the same file stays: this
    /// one goes beside it, as `<name> (2).md`, unless it is the same. What is
    /// no file there is passed over; what cannot be read is an error, and the
    /// round is tried again.
    fn keep_unsent(&self, path: &str, bytes: &[u8]) -> anyhow::Result<()> {
        let rel = match teammate_of(path) {
            Some(id) => format!("{id}/sync-leftovers/{}", &path[id.len() + 1..]),
            None => format!(".shared/{}/sync-leftovers/{path}", self.workspace),
        };
        let refused = || anyhow::anyhow!("an edit not sent yet cannot be kept in sync-leftovers");
        let (stem, ext) = rel.rsplit_once('.').unwrap_or((&rel, "md"));
        for n in 1..=MOST_LEFTOVERS {
            let to = if n == 1 { rel.clone() } else { format!("{stem} ({n}).{ext}") };
            match std::fs::symlink_metadata(self.root.join(&to)) {
                Err(e) if missing(&e) => return crate::team_memory::write_bytes(self.root, &to, bytes, 0o600),
                Err(_) => return Err(refused()),
                Ok(m) if !m.is_file() => continue,
                Ok(_) => {}
            }
            let (f, _) = crate::team_memory::open_file(self.root, &to).map_err(|_| refused())?;
            let mut there = Vec::new();
            std::io::Read::read_to_end(&mut std::io::Read::take(f, bytes.len() as u64 + 1), &mut there).map_err(|_| refused())?;
            if there == bytes {
                return Ok(());
            }
        }
        anyhow::bail!("sync-leftovers holds {MOST_LEFTOVERS} edits of one file already: move them away")
    }
}

/// Makes the folders of workspace `ws`'s team folder in the team folder
/// `root` that are missing, before its first round writes there: the
/// shared folder's `history/` and `conflicts/`, and each of `ids`'
/// `memory/{log,notes,history}`, `notes/`, `plans/` and `conflicts/`.
/// Folders only, never a file: an empty `MEMORY.md` made here would be
/// offered as an edit. None is made through a link.
pub fn ensure_folders(root: &std::path::Path, ws: &str, ids: &[String]) -> anyhow::Result<()> {
    let mut folders = vec![format!(".shared/{ws}/history"), format!(".shared/{ws}/conflicts")];
    for id in ids.iter().filter(|id| is_teammate_part(id)) {
        folders.extend(["memory/log", "memory/notes", "memory/history", "notes", "plans", "conflicts"].map(|f| format!("{id}/{f}")));
    }
    for folder in folders {
        crate::team_memory::make_folders(root, &folder)?;
    }
    Ok(())
}

/// What teammate `id`'s folder in the team folder `root` keeps on this
/// host and does not sync (X127), by its path in the teammate's folder:
/// whatever is not on the allow list (a name outside it, a dot name, a
/// name that is not ASCII, a folder deeper than it goes), a link, a file
/// with an executable bit or past 1 MiB, and a day log older than
/// [`LOG_DAYS`] at `now_ms`. Each folder off the list is named once, with a
/// `/`, and not looked into. Not listed: the teammate's copy of `TEAM.md`,
/// which each host makes, its leftovers, the files of its channels' posts
/// (X145), and `.DS_Store`.
pub fn not_synced(root: &std::path::Path, id: &str, now_ms: u64) -> Vec<String> {
    if !is_teammate_part(id) {
        return Vec::new();
    }
    let ids = [id.to_string()];
    let disk = TeamDisk::new(root, "", &ids, now_ms);
    let fine = |path: &str| use_synced(&disk, path);
    let (mut out, mut seen, mut stack) = (Vec::new(), 0, vec![String::new()]);
    'walk: while let Some(rel) = stack.pop() {
        let at = if rel.is_empty() { id.to_string() } else { format!("{id}/{rel}") };
        // One that cannot be listed whole stops the sync, so it is named.
        let Ok(names) = disk.names(&at) else {
            out.push(format!("{rel}/"));
            continue;
        };
        for name in names {
            seen += 1;
            if seen > MOST_ENTRIES {
                break 'walk;
            }
            let inner = if rel.is_empty() { name.clone() } else { format!("{rel}/{name}") };
            if name == ".DS_Store" || ["memory/TEAM.md", "sync-leftovers", "channel-files"].contains(&inner.as_str()) {
                continue;
            }
            let path = format!("{id}/{inner}");
            let is_dir = crate::team_memory::confined(root, &path).ok().and_then(|p| std::fs::symlink_metadata(p).ok()).is_some_and(|m| m.is_dir());
            if is_dir {
                // A folder of the list is looked into; any other is named.
                if goes_into(&inner) {
                    stack.push(inner);
                } else {
                    out.push(format!("{inner}/"));
                }
            } else if !fine(&path) {
                out.push(inner);
            }
        }
    }
    out.sort();
    out
}

/// Whether file `path` of the team folder syncs from `disk`.
fn use_synced(disk: &TeamDisk, path: &str) -> bool {
    use crate::synced_disk::FolderDisk;
    disk.knows(path)
}

/// Whether `inner`, a folder in a teammate's folder, holds files of the
/// allow list.
fn goes_into(inner: &str) -> bool {
    let parts: Vec<&str> = inner.split('/').collect();
    match parts.as_slice() {
        ["memory"] | ["memory", "log" | "notes" | "history"] | ["notes"] | ["plans"] | ["conflicts"] => true,
        ["memory", "history", day] => crate::team_memory::is_day(day),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "5f2a9c1e7b3d";

    #[test]
    fn names_one_letter_case_apart_are_held_back_all_of_them_and_no_other() {
        let names = [
            "TEAM.md",
            "5f2a9c1e7b3d/notes/Plan.md",
            "5f2a9c1e7b3d/notes/plan.md",
            "5f2a9c1e7b3d/notes/PLAN.md",
            "5f2a9c1e7b3d/plans/plan.md",
            "5f2a9c1e7b3d/notes/a.md",
            "5f2a9c1e7b3d/memory/notes/Ideas.md",
            "5f2a9c1e7b3d/memory/notes/ideas.md",
        ];
        let held: Vec<String> = case_pairs(names).into_iter().collect();
        assert_eq!(
            held,
            [
                "5f2a9c1e7b3d/memory/notes/Ideas.md",
                "5f2a9c1e7b3d/memory/notes/ideas.md",
                "5f2a9c1e7b3d/notes/PLAN.md",
                "5f2a9c1e7b3d/notes/Plan.md",
                "5f2a9c1e7b3d/notes/plan.md",
            ]
        );
        assert!(case_pairs(["5f2a9c1e7b3d/notes/a.md", "5f2a9c1e7b3d/notes/b.md"]).is_empty());
    }

    #[test]
    fn the_allow_list_takes_the_shared_files_and_a_teammates_memory_notes_and_plans() {
        for path in [
            "TEAM.md",
            "history/2026-12-19/TEAM.md",
            "conflicts/0123456789abcdef.md",
            "5f2a9c1e7b3d/memory/MEMORY.md",
            "5f2a9c1e7b3d/memory/log/2026-12-19.md",
            "5f2a9c1e7b3d/memory/notes/release-steps.md",
            "5f2a9c1e7b3d/memory/history/2026-12-19/MEMORY.md",
            "5f2a9c1e7b3d/notes/Plan for Q1.md",
            "5f2a9c1e7b3d/notes/todo.txt",
            "5f2a9c1e7b3d/plans/v2_rollout-1.md",
            "5f2a9c1e7b3d/conflicts/fedcba9876543210.md",
            "gone/5f2a9c1e7b3d",
        ] {
            assert!(is_team_path(path), "{path}");
        }
    }

    #[test]
    fn the_allow_list_refuses_agent_files_their_letter_case_dot_names_other_text_and_depth() {
        for path in [
            // Agent files, at the top and in a teammate's folder.
            ".claude/skills/x/SKILL.md",
            "5f2a9c1e7b3d/.claude/skills/x/SKILL.md",
            "5f2a9c1e7b3d/.claude/settings.json",
            "CLAUDE.local.md",
            "5f2a9c1e7b3d/CLAUDE.local.md",
            "5f2a9c1e7b3d/notes/CLAUDE.local.md",
            "5f2a9c1e7b3d/.mcp.json",
            // A letter-case variant of each, and of the list's own parts.
            ".Claude/skills/x/SKILL.md",
            "5f2a9c1e7b3d/.Claude/skills/x/SKILL.md",
            "claude.local.md",
            "5f2a9c1e7b3d/notes/claude.LOCAL.md",
            "5f2a9c1e7b3d/notes/agents.md",
            "5f2a9c1e7b3d/Memory/MEMORY.md",
            "5f2a9c1e7b3d/memory/memory.md",
            "team.md",
            // A decomposed-Unicode name: e and a combining acute accent.
            "5f2a9c1e7b3d/notes/cafe\u{301}.md",
            "5f2a9c1e7b3d/notes/caf\u{e9}.md",
            // Dot names at any depth.
            "5f2a9c1e7b3d/notes/.hidden.md",
            "5f2a9c1e7b3d/memory/notes/.DS_Store",
            ".shared/ws/TEAM.md",
            // Not text, or no name of the list.
            "5f2a9c1e7b3d/notes/run.sh",
            "5f2a9c1e7b3d/notes/x.MD",
            "5f2a9c1e7b3d/memory/TEAM.md",
            "5f2a9c1e7b3d/memory/log/yesterday.md",
            "5f2a9c1e7b3d/chats/1.json",
            "5f2a9c1e7b3d/conflicts/note.md",
            // Deeper than the list.
            "5f2a9c1e7b3d/notes/drafts/a.md",
            "5f2a9c1e7b3d/memory/history/2026-12-19/old/MEMORY.md",
            // No teammate's folder.
            "Mira/notes/a.md",
            "history/notes/a.md",
            "gone/history",
            "gone/5f2a9c1e7b3d/notes/a.md",
            "gone/notes/a.md",
            "../5f2a9c1e7b3d/notes/a.md",
            "5f2a9c1e7b3d//notes/a.md",
            "",
        ] {
            assert!(!is_team_path(path), "{path:?}");
        }
    }

    #[test]
    fn a_teammates_files_are_its_homes_but_memory_md_and_the_history_is_the_central_hosts() {
        use crate::synced_store::Writer;
        assert_eq!(writer("TEAM.md"), Writer::Any);
        assert_eq!(writer("history/2026-12-19/TEAM.md"), Writer::Central);
        assert_eq!(writer("5f2a9c1e7b3d/memory/MEMORY.md"), Writer::Any);
        assert_eq!(writer("5f2a9c1e7b3d/memory/history/2026-12-19/MEMORY.md"), Writer::Central);
        assert_eq!(writer("5f2a9c1e7b3d/memory/log/2026-12-19.md"), Writer::Home(ID));
        assert_eq!(writer("5f2a9c1e7b3d/notes/a.md"), Writer::Home(ID));
        assert_eq!(writer("5f2a9c1e7b3d/plans/a.md"), Writer::Home(ID));
        assert_eq!(writer("5f2a9c1e7b3d/conflicts/0123456789abcdef.md"), Writer::Any);
        assert_eq!(writer("gone/5f2a9c1e7b3d"), Writer::Central);
    }

    #[test]
    fn a_change_in_a_teammates_memory_notes_or_plans_or_to_team_md_starts_a_round_and_no_other() {
        for rel in [".shared/ws-1/TEAM.md", ".shared/ws-1/history/2026-12-19/TEAM.md", "5f2a9c1e7b3d/memory/MEMORY.md", "5f2a9c1e7b3d/memory/log", "5f2a9c1e7b3d/notes/a.md", "5f2a9c1e7b3d/plans/v2.md"] {
            assert!(touches(rel), "{rel}");
        }
        for rel in [".shared/ws-1/wiki/index.md", ".store/team/ws-1/head.json", "5f2a9c1e7b3d/notes/.DS_Store", "5f2a9c1e7b3d/.claude/settings.json", "5f2a9c1e7b3d/chats", "5f2a9c1e7b3d", "Mira/notes/a.md", ".shared/ws-1/.TEAM.md.tmp"] {
            assert!(!touches(rel), "{rel}");
        }
    }

    #[test]
    fn a_copy_set_aside_is_kept_in_its_teammates_folder_and_team_mds_in_the_shared_one() {
        assert_eq!(aside_dir("5f2a9c1e7b3d/memory/MEMORY.md"), "5f2a9c1e7b3d/");
        assert_eq!(aside_dir("TEAM.md"), "");
        assert_eq!(aside_dir("conflicts/0123456789abcdef.md"), "");
    }

    #[test]
    fn day_logs_sync_for_ninety_days_and_the_central_host_drops_them_a_day_later() {
        // 2026-12-20 12:00 UTC.
        let now = 1_797_768_000_000;
        let log = |day: &str| format!("{ID}/memory/log/{day}.md");
        assert!(in_window(&log("2026-12-20"), now));
        assert!(in_window(&log("2026-09-21"), now), "90 days before");
        assert!(!in_window(&log("2026-09-20"), now), "91 days before");
        assert!(!expired(&log("2026-09-20"), now));
        assert!(expired(&log("2026-09-19"), now), "92 days before");
        assert!(in_window(&format!("{ID}/memory/MEMORY.md"), now));
        assert!(!expired(&format!("{ID}/memory/history/2020-01-01/MEMORY.md"), now));
    }

    /// Rounds of a workspace's team folder between a central host `mini`
    /// and members `book` and `air`, as their daemons run them (X127).
    /// Teammate [`ID`]'s home is `book` unless a test moves it.
    mod rounds {
        use super::*;
        use crate::account::Log;
        use crate::synced_folder::{Blob, Head, Manifest, Purges, Refused, Shape, Version, check_shaped};
        use crate::synced_store::{Authors, LIVE_CAP, STORE_CAP, Store, TEAM};
        use crate::synced_transfer::{Folder, Member, Received, Seen, bundle_head, encode_bundle, offer_round, receive, take_round};
        use moonlet_proto::types::Stamp;
        use std::collections::{BTreeMap, BTreeSet};
        use std::path::Path;

        const WS: &str = "ws-1";
        const DAY: u64 = 86_400_000;

        fn now() -> u64 {
            crate::account::now_ms()
        }

        fn sha(bytes: &[u8]) -> Blob {
            use sha2::{Digest, Sha256};
            Blob(Sha256::digest(bytes).into())
        }

        /// The day `n` days before `at`, in UTC.
        fn day_ago(at: u64, n: u64) -> String {
            // Howard Hinnant's civil_from_days.
            let z = ((at - n * DAY) / DAY) as i64 + 719_468;
            let era = z.div_euclid(146_097);
            let doe = z - era * 146_097;
            let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
            let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
            let mp = (5 * doy + 2) / 153;
            let d = doy - (153 * mp + 2) / 5 + 1;
            let m = if mp < 10 { mp + 3 } else { mp - 9 };
            let y = yoe + era * 400 + i64::from(m <= 2);
            format!("{y:04}-{m:02}-{d:02}")
        }

        #[test]
        fn a_day_is_named_in_utc() {
            // 2026-12-20 12:00 UTC.
            assert_eq!(day_ago(1_797_768_000_000, 0), "2026-12-20");
            assert_eq!(day_ago(1_797_768_000_000, 91), "2026-09-20");
        }

        /// Who writes what, as host `me` knows it: `mini` the central host,
        /// [`ID`]'s home `home`, and every host ever its home `ever`.
        fn authors(me: &str, home: &str, ever: &[&str]) -> Authors {
            Authors {
                me: me.into(),
                central: "mini".into(),
                home: BTreeMap::from([(ID.to_string(), home.to_string())]),
                ever: BTreeMap::from([(ID.to_string(), ever.iter().map(|h| h.to_string()).collect())]),
                gone: BTreeSet::new(),
            }
        }

        /// A bundle of `files`, each stamped now by `member`, held to no
        /// rule: what a host on another moonlet, or a forged one, may send.
        fn bundle(member: &str, files: &[(&str, &[u8])]) -> Vec<u8> {
            let at = now();
            let (mut m, mut blobs) = (Manifest::new(), BTreeMap::new());
            for (n, (path, bytes)) in files.iter().enumerate() {
                let blob = sha(bytes);
                m.insert(path.to_string(), Version { stamp: Stamp { ms: at, n: n as u32, member: member.into() }, blob: Some(blob), base: None, of: None });
                blobs.insert(blob, bytes.to_vec());
            }
            let any = Shape { max_depth: 99, max_files: 99_999, aside_dir: |_| "", folds_case: false };
            encode_bundle(&check_shaped(m, &any, |_| true).unwrap(), &blobs)
        }

        struct Central {
            _team: tempfile::TempDir,
            store: Store,
            head: Head,
            clock: Log,
            members: BTreeSet<String>,
            purges: Purges,
            authors: Authors,
        }

        impl Central {
            fn new() -> Central {
                let team = tempfile::tempdir().unwrap();
                let store = Store::open(team.path(), "team", WS, &[WS.to_string()]).unwrap();
                let members = ["mini.aaaaaa", "book.bbbbbb", "air.cccccc"].map(String::from).into();
                Central { _team: team, store, head: Head::default(), clock: Log::new("mini.aaaaaa"), members, purges: Purges::default(), authors: authors("mini", "book", &["book"]) }
            }

            fn receive_at(&mut self, from: &str, bytes: &[u8], at: u64) -> Result<Received, Refused> {
                let folder = Folder { kind: "team", workspace: WS, is_file: &TEAM.is_file, members: &self.members, purges: &self.purges, live_cap: LIVE_CAP, store_cap: STORE_CAP, authors: &self.authors };
                receive(&self.store, &mut self.head, &folder, from, bytes, &mut self.clock, at)
            }

            fn receive(&mut self, from: &str, bytes: &[u8]) -> Result<Received, Refused> {
                self.receive_at(from, bytes, now())
            }

            fn paths(&self) -> Vec<String> {
                self.head.files.keys().cloned().collect()
            }
        }

        /// A member host, its team folder `team`, holding teammate [`ID`].
        struct Host {
            team: tempfile::TempDir,
            store: Store,
            mine: Manifest,
            seen: Seen,
            clock: Log,
            authors: Authors,
            /// The workspace's teammates it lists.
            ids: Vec<String>,
            /// Whether it has not heard of its central host's purges yet.
            unheard: bool,
            /// Whether its rounds are cut short once the offer is taken.
            cut: bool,
        }

        impl Host {
            fn new(log: &str, authors: Authors) -> Host {
                let team = tempfile::tempdir().unwrap();
                let store = Store::open(team.path(), "team", WS, &[WS.to_string()]).unwrap();
                ensure_folders(team.path(), WS, &[ID.to_string()]).unwrap();
                Host { team, store, mine: Manifest::new(), seen: Seen::new(), clock: Log::new(log), authors, ids: vec![ID.to_string()], unheard: false, cut: false }
            }

            fn root(&self) -> &Path {
                self.team.path()
            }

            fn write(&self, rel: &str, text: &str) {
                let file = self.root().join(rel);
                std::fs::create_dir_all(file.parent().unwrap()).unwrap();
                std::fs::write(file, text).unwrap();
            }

            fn read(&self, rel: &str) -> Option<String> {
                std::fs::read_to_string(self.root().join(rel)).ok()
            }

            /// One round with `c` at `at`: offer, put, fetch, take.
            fn round_at(&mut self, c: &mut Central, at: u64) -> anyhow::Result<Received> {
                self.round_with(c, at, |_| {})
            }

            /// [`Self::round_at`], with `between` run on its team folder
            /// after the round read its disk and before it takes the head.
            fn round_with(&mut self, c: &mut Central, at: u64, between: impl FnOnce(&Path)) -> anyhow::Result<Received> {
                let ids = self.ids.clone();
                let none = Purges::default();
                let team = self.team.path().to_path_buf();
                let disk = TeamDisk::new(&team, WS, &ids, at);
                let mut member = Member { store: &mut self.store, place: &disk, seen: &mut self.seen };
                let folder = Folder { kind: "team", workspace: WS, is_file: &TEAM.is_file, members: &c.members, purges: if self.unheard { &none } else { &c.purges }, live_cap: LIVE_CAP, store_cap: STORE_CAP, authors: &self.authors };
                let offer = offer_round(&mut member, &mut self.mine, &folder, &mut self.clock, at, false)?;
                between(&team);
                let got = {
                    let folder = Folder { authors: &c.authors, purges: &c.purges, ..folder };
                    receive(&c.store, &mut c.head, &folder, self.clock.member(), &offer.bundle, &mut c.clock, at).map_err(|e| anyhow::anyhow!("{e:?}"))?
                };
                if self.cut {
                    return Ok(got);
                }
                let fetched = bundle_head(&c.store, &c.head, &offer.have, &TEAM.is_file)?;
                let (mine, _) = take_round(&mut member, &offer, &fetched, &folder, &mut self.clock, at)?;
                self.mine = mine;
                Ok(got)
            }

            fn round(&mut self, c: &mut Central) -> anyhow::Result<Received> {
                self.round_at(c, now())
            }

            /// Takes `fetched` as its central host's head, after its offer.
            fn take(&mut self, fetched: &[u8]) -> anyhow::Result<()> {
                let (ids, at) = (self.ids.clone(), now());
                let team = self.team.path().to_path_buf();
                let disk = TeamDisk::new(&team, WS, &ids, at);
                let mut member = Member { store: &mut self.store, place: &disk, seen: &mut self.seen };
                let (members, purges) = (BTreeSet::new(), Purges::default());
                let folder = Folder { kind: "team", workspace: WS, is_file: &TEAM.is_file, members: &members, purges: &purges, live_cap: LIVE_CAP, store_cap: STORE_CAP, authors: &self.authors };
                let offer = offer_round(&mut member, &mut self.mine, &folder, &mut self.clock, at, false)?;
                self.mine = take_round(&mut member, &offer, fetched, &folder, &mut self.clock, at)?.0;
                Ok(())
            }
        }

        fn note(name: &str) -> String {
            format!("{ID}/notes/{name}")
        }

        /// Files offered, each a path and its bytes.
        type Files = Vec<(String, Vec<u8>)>;

        /// The paths the plan names as refused, each with why: on the wire a
        /// link or an executable bit cannot be said, so those are the disk's
        /// (below).
        fn forbidden() -> Vec<(Files, Refused)> {
            let one = |path: &str| vec![(path.to_string(), b"x\n".to_vec())];
            vec![
                (one(".claude/skills/x/SKILL.md"), Refused::NotAFile),
                (one("5f2a9c1e7b3d/.claude/skills/x/SKILL.md"), Refused::NotAFile),
                (one("CLAUDE.local.md"), Refused::NotAFile),
                (one("5f2a9c1e7b3d/CLAUDE.local.md"), Refused::NotAFile),
                (one("5f2a9c1e7b3d/notes/CLAUDE.local.md"), Refused::NotAFile),
                (one(".Claude/skills/x/SKILL.md"), Refused::NotAFile),
                (one("5f2a9c1e7b3d/.CLAUDE/skills/x/SKILL.md"), Refused::NotAFile),
                (one("claude.local.md"), Refused::NotAFile),
                (one("5f2a9c1e7b3d/notes/Claude.Local.md"), Refused::NotAFile),
                (one("5f2a9c1e7b3d/notes/cafe\u{301}.md"), Refused::NotAFile),
                (one("5f2a9c1e7b3d/notes/.git/config.md"), Refused::NotAFile),
                (one("5f2a9c1e7b3d/memory/history/2026-12-19/old/MEMORY.md"), Refused::TooDeep),
                (vec![(note("Plan.md"), b"a\n".to_vec()), (note("plan.md"), b"b\n".to_vec())], Refused::Folded),
                (vec![(note("big.md"), vec![b'x'; 1024 * 1024 + 1])], Refused::TooBig),
            ]
        }

        #[test]
        fn the_central_host_refuses_a_whole_offer_holding_a_path_off_the_allow_list() {
            let mut c = Central::new();
            for (files, why) in forbidden() {
                let mut all: Vec<(&str, &[u8])> = files.iter().map(|(p, b)| (p.as_str(), b.as_slice())).collect();
                let fine = note("a.md");
                all.push((&fine, b"fine\n"));
                assert_eq!(c.receive("book.bbbbbb", &bundle("book.bbbbbb", &all)), Err(why), "{:?}", files.iter().map(|(p, _)| p).collect::<Vec<_>>());
            }
            assert_eq!(c.head, Head::default(), "nothing of any offer was taken");
        }

        #[test]
        fn a_member_refuses_a_whole_head_holding_a_path_off_the_allow_list_and_writes_none_of_it() {
            for (files, why) in forbidden() {
                let mut air = Host::new("air.cccccc", authors("air", "book", &["book"]));
                let mut all: Vec<(&str, &[u8])> = files.iter().map(|(p, b)| (p.as_str(), b.as_slice())).collect();
                let fine = note("a.md");
                all.push((&fine, b"fine\n"));
                let e = air.take(&bundle("mini.aaaaaa", &all)).unwrap_err();
                assert!(format!("{e:#}").contains(&format!("{why:?}")), "{e:#}");
                assert_eq!(air.read(&fine), None, "nothing of the head was written");
            }
        }

        #[test]
        fn a_history_write_from_a_member_is_refused_whole_at_the_central_host_and_at_a_member() {
            let mut c = Central::new();
            let shared = "history/2026-12-19/TEAM.md".to_string();
            let own = format!("{ID}/memory/history/2026-12-19/MEMORY.md");
            for path in [&shared, &own] {
                // From the teammate's home too: the history is the central host's.
                let offer = bundle("book.bbbbbb", &[(path, b"old\n"), ("TEAM.md", b"# Team\n")]);
                assert_eq!(c.receive("book.bbbbbb", &offer), Err(Refused::NotAllowed), "{path}");
                let mut air = Host::new("air.cccccc", authors("air", "book", &["book"]));
                let e = air.take(&bundle("book.bbbbbb", &[(path, b"old\n"), ("TEAM.md", b"# Team\n")])).unwrap_err();
                assert!(format!("{e:#}").contains("NotAllowed"), "{e:#}");
                assert_eq!(air.read(".shared/ws-1/TEAM.md"), None);
            }
            assert_eq!(c.head, Head::default());
            // The central host's own copy is every member's to take.
            let mut air = Host::new("air.cccccc", authors("air", "book", &["book"]));
            air.take(&bundle("mini.aaaaaa", &[(&shared, b"old\n"), (&own, b"# Mira\n")])).unwrap();
            assert_eq!(air.read(".shared/ws-1/history/2026-12-19/TEAM.md").as_deref(), Some("old\n"));
            assert_eq!(air.read(&own).as_deref(), Some("# Mira\n"));
        }

        #[test]
        fn an_offer_of_another_hosts_teammate_folder_is_refused_but_memory_md_and_team_md_are_taken() {
            let mut c = Central::new();
            let log = format!("{ID}/memory/log/2026-12-19.md");
            for path in [note("a.md"), format!("{ID}/plans/v2.md"), log.clone(), format!("{ID}/memory/notes/x.md")] {
                let offer = bundle("air.cccccc", &[(&path, b"air's\n")]);
                assert_eq!(c.receive("air.cccccc", &offer), Err(Refused::NotAllowed), "{path}");
            }
            let memory = format!("{ID}/memory/MEMORY.md");
            c.receive("air.cccccc", &bundle("air.cccccc", &[(&memory, b"# Mira\n"), ("TEAM.md", b"# Team\n")])).unwrap();
            assert_eq!(c.paths(), [memory.clone(), "TEAM.md".to_string()]);
            // Its home's are taken.
            c.receive("book.bbbbbb", &bundle("book.bbbbbb", &[(&note("a.md"), b"book's\n")])).unwrap();
            assert!(c.head.files.contains_key(&note("a.md")));
        }

        #[test]
        fn a_host_that_is_not_the_home_offers_none_of_the_teammates_own_files_and_its_round_goes_through() {
            let mut c = Central::new();
            let mut air = Host::new("air.cccccc", authors("air", "book", &["book"]));
            air.write(&note("a.md"), "air's\n");
            air.write(&format!("{ID}/memory/MEMORY.md"), "# Mira\n");
            air.round(&mut c).unwrap();
            assert_eq!(c.paths(), [format!("{ID}/memory/MEMORY.md")]);
            assert_eq!(air.read(&note("a.md")).as_deref(), Some("air's\n"), "it stays on its host");
        }

        #[test]
        fn after_a_home_move_the_old_homes_unsent_edit_is_kept_in_sync_leftovers_and_the_new_homes_written() {
            let mut c = Central::new();
            let mut book = Host::new("book.bbbbbb", authors("book", "book", &["book"]));
            let mut air = Host::new("air.cccccc", authors("air", "book", &["book"]));
            let a = note("a.md");
            book.write(&a, "one\n");
            book.round(&mut c).unwrap();
            air.round(&mut c).unwrap();
            assert_eq!(air.read(&a).as_deref(), Some("one\n"));
            // The central host moves the home to the Air; the MacBook edits
            // before its next round.
            c.authors = authors("mini", "air", &["book", "air"]);
            book.authors = authors("book", "air", &["book", "air"]);
            air.authors = authors("air", "air", &["book", "air"]);
            book.write(&a, "two, not sent\n");
            air.write(&a, "three\n");
            air.round(&mut c).unwrap();
            book.round(&mut c).unwrap();
            assert_eq!(c.head.files[&a].blob, Some(sha(b"three\n")));
            assert_eq!(book.read(&a).as_deref(), Some("three\n"));
            assert_eq!(book.read(&format!("{ID}/sync-leftovers/notes/a.md")).as_deref(), Some("two, not sent\n"));
            // Kept once: the next round has nothing more to keep.
            book.round(&mut c).unwrap();
            assert_eq!(book.read(&a).as_deref(), Some("three\n"));
        }

        #[test]
        fn after_a_home_move_the_old_homes_offer_of_a_note_is_refused_the_new_homes_taken_and_its_older_version_still_reads() {
            let mut c = Central::new();
            let mut book = Host::new("book.bbbbbb", authors("book", "book", &["book"]));
            let (a, b) = (note("a.md"), note("b.md"));
            book.write(&a, "before the move\n");
            book.round(&mut c).unwrap();
            // The central host moves the home to the Air. The MacBook has not
            // heard, and offers a note: refused whole.
            c.authors = authors("mini", "air", &["book", "air"]);
            book.write(&b, "book's, after the move\n");
            let e = book.round(&mut c).unwrap_err();
            assert!(format!("{e:#}").contains("NotAllowed"), "{e:#}");
            assert_eq!(c.paths(), [a.clone()]);
            assert_eq!(c.receive("book.bbbbbb", &bundle("book.bbbbbb", &[(&b, b"book's\n")])), Err(Refused::NotAllowed));
            // The Air's is taken.
            let mut air = Host::new("air.cccccc", authors("air", "air", &["book", "air"]));
            air.write(&b, "air's\n");
            air.round(&mut c).unwrap();
            assert_eq!(c.head.files[&b].blob, Some(sha(b"air's\n")));
            // The MacBook's version from before the move reads on every
            // member, the MacBook too once it hears of the move.
            book.authors = authors("book", "air", &["book", "air"]);
            let mut mini = Host::new("mini.aaaaaa", authors("mini", "air", &["book", "air"]));
            for host in [&mut book, &mut air, &mut mini] {
                host.round(&mut c).unwrap();
                assert_eq!(host.read(&a).as_deref(), Some("before the move\n"));
                assert_eq!(host.read(&b).as_deref(), Some("air's\n"));
            }
        }

        /// The names in [`ID`]'s `notes/` on `h`, as its disk spells them.
        fn notes_on(h: &Host) -> Vec<String> {
            let mut all: Vec<String> = std::fs::read_dir(h.root().join(ID).join("notes")).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
            all.sort();
            all
        }

        /// X127: one member has `Plan.md` in the head, another offers a
        /// `plan.md` of its own: they are one file changed on two hosts, so
        /// the head keeps one name with the later text and sets the other
        /// text aside. Every round after goes through, on both.
        #[test]
        fn two_spellings_of_one_name_met_at_once_are_one_file_in_the_head() {
            let mut c = Central::new();
            let mut book = Host::new("book.bbbbbb", authors("book", "book", &["book"]));
            let mut air = Host::new("air.cccccc", authors("air", "air", &["book", "air"]));
            let at = now();
            book.write(&note("Plan.md"), "from the book\n");
            book.round_at(&mut c, at).unwrap();
            // Its home is the Air now, which has not taken the head yet.
            (c.authors, book.authors) = (authors("mini", "air", &["book", "air"]), authors("book", "air", &["book", "air"]));
            air.write(&note("plan.md"), "from the air\n");
            air.round_at(&mut c, at + 1_000).unwrap();
            for n in 2..4 {
                book.round_at(&mut c, at + n * 1_000).unwrap();
                air.round_at(&mut c, at + n * 1_000 + 500).unwrap();
            }
            for h in [&book, &air] {
                assert_eq!(notes_on(h), ["Plan.md"]);
                assert!(h.read(&note("Plan.md")).unwrap().ends_with("from the air\n"));
                let aside: Vec<_> = std::fs::read_dir(h.root().join(ID).join("conflicts")).unwrap().map(|e| std::fs::read_to_string(e.unwrap().path()).unwrap()).collect();
                assert_eq!(aside, ["from the book\n"]);
            }
        }

        /// X127: a file renamed to another letter case goes round under its
        /// new name, whichever of the two sorts first, and stays.
        #[test]
        fn a_file_renamed_to_another_letter_case_goes_round_by_its_new_name() {
            let mut c = Central::new();
            let mut book = Host::new("book.bbbbbb", authors("book", "book", &["book"]));
            let mut air = Host::new("air.cccccc", authors("air", "book", &["book"]));
            let mut at = now();
            book.write(&note("Plan.md"), "the plan\n");
            for (from, to) in [("Plan.md", "Plan.md"), ("Plan.md", "plan.md"), ("plan.md", "Plan.md")] {
                std::fs::rename(book.root().join(note(from)), book.root().join(note(to))).unwrap();
                for _ in 0..2 {
                    at += 1_000;
                    book.round_at(&mut c, at).unwrap();
                    air.round_at(&mut c, at + 500).unwrap();
                    for h in [&book, &air] {
                        assert_eq!(notes_on(h), [to]);
                        assert_eq!(h.read(&note(to)).as_deref(), Some("the plan\n"));
                    }
                }
            }
        }

        /// X127: a purge of a name takes no file of another letter case.
        #[test]
        fn a_file_is_not_removed_by_another_spelling_of_its_name() {
            let book = Host::new("book.bbbbbb", authors("book", "book", &["book"]));
            book.write(&note("plan.md"), "the plan\n");
            let ids = [ID.to_string()];
            crate::synced_disk::FolderDisk::remove(&TeamDisk::new(book.root(), WS, &ids, now()), &note("Plan.md")).unwrap();
            assert_eq!(notes_on(&book), ["plan.md"]);
        }

        /// Sets the permissions of `rel` in `h`'s team folder.
        fn chmod(h: &Host, rel: &str, mode: u32) {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(h.root().join(rel), std::fs::Permissions::from_mode(mode)).unwrap();
        }

        /// X127: what a host cannot read just now, a folder it cannot list or
        /// a file it cannot open, is not taken for deleted: its round fails,
        /// and goes through once it can.
        #[test]
        fn a_file_a_host_cannot_read_is_not_offered_as_deleted() {
            let mut c = Central::new();
            let mut book = Host::new("book.bbbbbb", authors("book", "book", &["book"]));
            let mut air = Host::new("air.cccccc", authors("air", "book", &["book"]));
            let mut at = now();
            book.write(&note("a.md"), "a\n");
            book.write(&format!("{ID}/memory/notes/b.md"), "b\n");
            book.round_at(&mut c, at).unwrap();
            air.round_at(&mut c, at).unwrap();
            let notes = format!("{ID}/notes");
            for (rel, shut, open, why) in [
                (notes.clone(), 0o300, 0o700, "a folder of the team folder cannot be listed"),
                (note("a.md"), 0o000, 0o600, "a file of the team folder cannot be read"),
            ] {
                at += 1_000;
                chmod(&book, &rel, shut);
                let round = book.round_at(&mut c, at).map_err(|e| e.to_string());
                chmod(&book, &rel, open);
                assert_eq!(round, Err(why.to_string()));
                book.round_at(&mut c, at + 200).unwrap();
                air.round_at(&mut c, at + 500).unwrap();
                assert_eq!(air.read(&note("a.md")).as_deref(), Some("a\n"));
            }
            for n in 0..5_001 {
                std::fs::write(book.root().join(&notes).join(format!("{n}.bin")), "").unwrap();
            }
            assert_eq!(book.round_at(&mut c, at + 1_000).map_err(|e| e.to_string()), Err("a folder of the team folder holds more than 5000 entries".to_string()));
            // Gone for real, it is deleted everywhere.
            std::fs::remove_dir_all(book.root().join(&notes)).unwrap();
            book.round_at(&mut c, at + 1_200).unwrap();
            air.round_at(&mut c, at + 1_500).unwrap();
            assert_eq!((air.read(&note("a.md")), air.read(&format!("{ID}/memory/notes/b.md")).as_deref()), (None, Some("b\n")));
        }

        /// X127: a file a host cannot look at is not removed, and it says so,
        /// so a purge of it is tried again.
        #[test]
        fn a_file_that_cannot_be_looked_at_is_not_said_to_be_removed() {
            use crate::synced_disk::FolderDisk;
            let book = Host::new("book.bbbbbb", authors("book", "book", &["book"]));
            book.write(&note("a.md"), "a\n");
            let ids = [ID.to_string()];
            let disk = TeamDisk::new(book.root(), WS, &ids, now());
            chmod(&book, &format!("{ID}/notes"), 0o600);
            let removed = disk.remove(&note("a.md")).map_err(|e| e.to_string());
            chmod(&book, &format!("{ID}/notes"), 0o700);
            assert_eq!(removed, Err("a file of the team folder cannot be removed".to_string()));
            disk.remove(&note("a.md")).unwrap();
            disk.remove(&note("a.md")).unwrap();
            assert_eq!(book.read(&note("a.md")), None);
        }

        /// X127: what a host had not sent is kept at each move, beside what
        /// an earlier move kept of the same file; the same text once.
        #[test]
        fn each_unsent_text_of_a_file_is_kept_in_sync_leftovers() {
            use crate::synced_disk::FolderDisk;
            let book = Host::new("book.bbbbbb", authors("book", "book", &["book"]));
            let ids = [ID.to_string()];
            let disk = TeamDisk::new(book.root(), WS, &ids, now());
            for text in ["first\n", "second\n", "first\n", "second\n", "third\n"] {
                disk.keep_unsent(&note("a.md"), text.as_bytes()).unwrap();
            }
            let folder = book.root().join(ID).join("sync-leftovers/notes");
            let mut kept: Vec<(String, String)> = std::fs::read_dir(folder).unwrap().map(|e| e.unwrap()).map(|e| (e.file_name().into_string().unwrap(), std::fs::read_to_string(e.path()).unwrap())).collect();
            kept.sort();
            assert_eq!(kept, [("a (2).md", "second\n"), ("a (3).md", "third\n"), ("a.md", "first\n")].map(|(n, t)| (n.to_string(), t.to_string())));
        }

        /// `text` of notes/a.md kept aside on `h`, on a thread of its own: one
        /// that never ends fails the test instead of holding it.
        fn kept_aside(h: &Host, text: &str) -> Result<(), String> {
            use crate::synced_disk::FolderDisk;
            let (root, text, (done, end)) = (h.root().to_path_buf(), text.to_string(), std::sync::mpsc::channel());
            std::thread::spawn(move || {
                let ids = [ID.to_string()];
                let kept = TeamDisk::new(&root, WS, &ids, now()).keep_unsent(&note("a.md"), text.as_bytes());
                let _ = done.send(kept.map_err(|e| e.to_string()));
            });
            end.recv_timeout(std::time::Duration::from_secs(5)).expect("it is still at it")
        }

        /// X127: while `sync-leftovers` cannot be read, what a host had not
        /// sent cannot be kept, and it says so, so its round is tried again.
        #[test]
        fn an_unsent_text_that_cannot_be_kept_is_an_error_at_once() {
            let book = Host::new("book.bbbbbb", authors("book", "book", &["book"]));
            kept_aside(&book, "first\n").unwrap();
            let refused = Err("an edit not sent yet cannot be kept in sync-leftovers".to_string());
            let kept = format!("{ID}/sync-leftovers/notes");
            for (at, closed, open) in [(kept.clone(), 0o000, 0o700), (format!("{kept}/a.md"), 0o000, 0o600)] {
                chmod(&book, &at, closed);
                let said = kept_aside(&book, "second\n");
                chmod(&book, &at, open);
                assert_eq!(said, refused, "{at}");
            }
            kept_aside(&book, "second\n").unwrap();
            assert_eq!(book.read(&format!("{kept}/a (2).md")).as_deref(), Some("second\n"));
        }

        /// X127: what is no file at a name in `sync-leftovers` is passed over
        /// and left as it is: a FIFO, a link, a folder.
        #[test]
        fn an_unsent_text_goes_beside_what_is_no_file() {
            let book = Host::new("book.bbbbbb", authors("book", "book", &["book"]));
            let kept = book.root().join(ID).join("sync-leftovers/notes");
            std::fs::create_dir_all(kept.join("a (3).md")).unwrap();
            let fifo = std::ffi::CString::new(kept.join("a.md").to_str().unwrap()).unwrap();
            assert_eq!(unsafe { libc::mkfifo(fifo.as_ptr(), 0o600) }, 0);
            std::os::unix::fs::symlink("/etc/hosts", kept.join("a (2).md")).unwrap();
            for _ in 0..2 {
                kept_aside(&book, "mine\n").unwrap();
            }
            assert_eq!(std::fs::read_to_string(kept.join("a (4).md")).unwrap(), "mine\n");
            assert_eq!(std::fs::read_dir(&kept).unwrap().count(), 4);
            assert!(std::fs::symlink_metadata(kept.join("a (2).md")).unwrap().is_symlink());
        }

        /// X127: a thousand texts of one file are kept, and no more.
        #[test]
        fn a_file_with_a_thousand_unsent_texts_takes_no_more() {
            let book = Host::new("book.bbbbbb", authors("book", "book", &["book"]));
            let kept = book.root().join(ID).join("sync-leftovers/notes");
            std::fs::create_dir_all(&kept).unwrap();
            std::fs::write(kept.join("a.md"), "1\n").unwrap();
            for n in 2..=999 {
                std::fs::write(kept.join(format!("a ({n}).md")), format!("{n}\n")).unwrap();
            }
            kept_aside(&book, "the last\n").unwrap();
            assert_eq!(std::fs::read_to_string(kept.join("a (1000).md")).unwrap(), "the last\n");
            assert_eq!(kept_aside(&book, "one more\n"), Err("sync-leftovers holds 1000 edits of one file already: move them away".to_string()));
            kept_aside(&book, "the last\n").unwrap();
        }

        #[test]
        fn a_members_own_file_in_conflicts_never_reaches_the_head_nor_another_member() {
            let mut c = Central::new();
            let (mine, shared) = (format!("{ID}/conflicts/0123456789abcdef.md"), "conflicts/fedcba9876543210.md".to_string());
            // Sent as is, by its home and by another member.
            for from in ["book.bbbbbb", "air.cccccc"] {
                c.receive(from, &bundle(from, &[(&mine, b"planted\n"), (&shared, b"planted\n"), ("TEAM.md", b"# Team\n")])).unwrap();
                assert_eq!(c.paths(), ["TEAM.md".to_string()], "{from}");
            }
            // Written on its home's disk.
            let mut book = Host::new("book.bbbbbb", authors("book", "book", &["book"]));
            book.write(&mine, "planted on disk\n");
            book.write(&format!(".shared/{WS}/{shared}"), "planted on disk\n");
            book.round(&mut c).unwrap();
            assert_eq!(c.paths(), ["TEAM.md".to_string()]);
            let mut air = Host::new("air.cccccc", authors("air", "book", &["book"]));
            air.round(&mut c).unwrap();
            assert_eq!((air.read(&mine), air.read(&format!(".shared/{WS}/{shared}"))), (None, None));
        }

        #[test]
        fn a_day_log_past_ninety_days_and_a_name_not_in_ascii_stay_on_their_host_listed_as_not_synced() {
            let (mut c, at) = (Central::new(), now());
            let mut book = Host::new("book.bbbbbb", authors("book", "book", &["book"]));
            let (old, new) = (day_ago(at, 91), day_ago(at, 1));
            book.write(&format!("{ID}/memory/log/{old}.md"), "old\n");
            book.write(&format!("{ID}/memory/log/{new}.md"), "new\n");
            book.write(&note("caf\u{e9}.md"), "x\n");
            book.write(&note("plan.md"), "y\n");
            book.round_at(&mut c, at).unwrap();
            assert_eq!(c.paths(), [format!("{ID}/memory/log/{new}.md"), note("plan.md")]);
            assert_eq!(not_synced(book.root(), ID, at), [format!("memory/log/{old}.md"), "notes/caf\u{e9}.md".to_string()]);
            assert_eq!(book.read(&format!("{ID}/memory/log/{old}.md")).as_deref(), Some("old\n"));
        }

        #[test]
        fn a_day_log_that_passes_ninety_days_leaves_the_head_and_stays_on_every_host() {
            let (mut c, at) = (Central::new(), now());
            let mut book = Host::new("book.bbbbbb", authors("book", "book", &["book"]));
            let mut air = Host::new("air.cccccc", authors("air", "book", &["book"]));
            let log = format!("{ID}/memory/log/{}.md", day_ago(at, 1));
            book.write(&log, "a line\n");
            book.round_at(&mut c, at).unwrap();
            air.round_at(&mut c, at).unwrap();
            assert_eq!(air.read(&log).as_deref(), Some("a line\n"));
            let later = at + 92 * DAY;
            book.round_at(&mut c, later).unwrap();
            air.round_at(&mut c, later).unwrap();
            assert_eq!(c.paths(), Vec::<String>::new(), "no copy set aside either");
            assert_eq!((book.read(&log).as_deref(), air.read(&log).as_deref()), (Some("a line\n"), Some("a line\n")));
            assert_eq!(not_synced(air.root(), ID, later), [log.strip_prefix(&format!("{ID}/")).unwrap().to_string()]);
        }

        #[test]
        fn a_link_and_an_executable_file_are_never_offered_nor_written_through() {
            use std::os::unix::fs::PermissionsExt;
            let mut c = Central::new();
            let outside = tempfile::tempdir().unwrap();
            let secret = outside.path().join("secret.md");
            std::fs::write(&secret, "secret\n").unwrap();
            let mut book = Host::new("book.bbbbbb", authors("book", "book", &["book"]));
            book.write(&note("run.md"), "#!/bin/sh\n");
            std::fs::set_permissions(book.root().join(note("run.md")), std::fs::Permissions::from_mode(0o755)).unwrap();
            std::os::unix::fs::symlink(&secret, book.root().join(note("link.md"))).unwrap();
            book.write(&note("a.md"), "from book\n");
            book.round(&mut c).unwrap();
            assert_eq!(c.paths(), [note("a.md")]);
            assert_eq!(not_synced(book.root(), ID, now()), ["notes/link.md", "notes/run.md"]);
            // A member with a link where the head's file goes writes
            // nothing through it.
            let mut air = Host::new("air.cccccc", authors("air", "book", &["book"]));
            std::os::unix::fs::symlink(&secret, air.root().join(note("a.md"))).unwrap();
            air.round(&mut c).unwrap();
            assert_eq!(std::fs::read_to_string(&secret).unwrap(), "secret\n");
            assert!(std::fs::symlink_metadata(air.root().join(note("a.md"))).unwrap().is_symlink());
            // A file it writes is the user's alone, never executable.
            let mut mini = Host::new("mini.aaaaaa", authors("mini", "book", &["book"]));
            mini.round(&mut c).unwrap();
            let mode = std::fs::metadata(mini.root().join(note("a.md"))).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }

        #[test]
        fn memory_md_edited_on_two_hosts_is_set_aside_in_the_teammates_conflicts_and_marked_on_both() {
            let (mut c, at) = (Central::new(), now());
            let mut book = Host::new("book.bbbbbb", authors("book", "book", &["book"]));
            let mut air = Host::new("air.cccccc", authors("air", "book", &["book"]));
            let memory = format!("{ID}/memory/MEMORY.md");
            book.write(&memory, "# Mira\n");
            book.round_at(&mut c, at).unwrap();
            air.round_at(&mut c, at + 1).unwrap();
            book.write(&memory, "# Mira\nbook's line\n");
            air.write(&memory, "# Mira\nair's line\n");
            book.round_at(&mut c, at + 2).unwrap();
            air.round_at(&mut c, at + 3).unwrap();
            book.round_at(&mut c, at + 4).unwrap();
            let copies: Vec<&String> = c.head.files.keys().filter(|p| p.starts_with(&format!("{ID}/conflicts/"))).collect();
            assert_eq!(copies.len(), 1, "{:?}", c.paths());
            let id = copies[0].strip_prefix(&format!("{ID}/conflicts/")).unwrap().strip_suffix(".md").unwrap();
            let marker = format!("> **Changed on two hosts.** The other version is in `conflicts/{id}.md` in this teammate's folder. Keep what you want from it here, then delete this line.\n");
            for host in [&book, &air] {
                assert_eq!(host.read(&memory), Some(format!("{marker}# Mira\nair's line\n")));
                assert_eq!(host.read(copies[0]).as_deref(), Some("# Mira\nbook's line\n"));
            }
        }

        #[test]
        fn team_md_edited_on_two_hosts_is_set_aside_in_the_shared_folder_and_its_marker_says_the_team_folder() {
            let (mut c, at) = (Central::new(), now());
            let mut book = Host::new("book.bbbbbb", authors("book", "book", &["book"]));
            let mut air = Host::new("air.cccccc", authors("air", "book", &["book"]));
            let team = ".shared/ws-1/TEAM.md";
            book.write(team, "# Team\n");
            book.round_at(&mut c, at).unwrap();
            air.round_at(&mut c, at + 1).unwrap();
            book.write(team, "# Team\n- book's line\n");
            air.write(team, "# Team\n- air's line\n");
            book.round_at(&mut c, at + 2).unwrap();
            air.round_at(&mut c, at + 3).unwrap();
            book.round_at(&mut c, at + 4).unwrap();
            let copies: Vec<String> = c.paths().into_iter().filter(|p| p.starts_with("conflicts/")).collect();
            assert_eq!(copies.len(), 1, "{:?}", c.paths());
            let id = copies[0].strip_prefix("conflicts/").unwrap().strip_suffix(".md").unwrap();
            let marker = format!("> **Changed on two hosts.** The other version is in `conflicts/{id}.md` in the team folder. Keep what you want from it here, then delete this line.\n");
            for host in [&book, &air] {
                assert_eq!(host.read(team), Some(format!("{marker}# Team\n- air's line\n")));
                assert_eq!(host.read(&format!(".shared/ws-1/{}", copies[0])).as_deref(), Some("# Team\n- book's line\n"));
            }
            // The line deleted on the MacBook clears the mark on both.
            book.write(team, "# Team\n- air's line\n");
            book.round_at(&mut c, at + 5).unwrap();
            air.round_at(&mut c, at + 6).unwrap();
            assert_eq!(air.read(team).as_deref(), Some("# Team\n- air's line\n"));
        }

        #[test]
        fn a_teammate_let_go_leaves_the_head_its_folder_stays_on_every_host_and_no_later_offer_brings_it_back() {
            let (mut c, at) = (Central::new(), now());
            let mut book = Host::new("book.bbbbbb", authors("book", "book", &["book"]));
            let mut air = Host::new("air.cccccc", authors("air", "book", &["book"]));
            let (a, memory) = (note("a.md"), format!("{ID}/memory/MEMORY.md"));
            book.write(&a, "a note\n");
            book.write(&memory, "# Mira\n");
            book.write(".shared/ws-1/TEAM.md", "# Team\n");
            book.round_at(&mut c, at).unwrap();
            air.round_at(&mut c, at + 1).unwrap();
            assert_eq!(air.read(&a).as_deref(), Some("a note\n"));
            // Mira is let go: a delete on the log, heard by every host.
            c.authors.gone.insert(ID.to_string());
            for host in [&mut book, &mut air] {
                host.authors.gone.insert(ID.to_string());
                host.ids.clear();
            }
            book.write(&a, "after the let-go\n");
            book.round_at(&mut c, at + 2).unwrap();
            air.round_at(&mut c, at + 3).unwrap();
            assert_eq!(c.paths(), ["TEAM.md".to_string(), format!("gone/{ID}")]);
            assert_eq!((book.read(&a).as_deref(), book.read(&memory).as_deref()), (Some("after the let-go\n"), Some("# Mira\n")));
            assert_eq!((air.read(&a).as_deref(), air.read(&memory).as_deref()), (Some("a note\n"), Some("# Mira\n")));
            // An offer of her files from a host that has not heard: left out,
            // not refused.
            let late = bundle("book.bbbbbb", &[(&a, b"late\n"), (&memory, b"# Mira again\n")]);
            c.receive("book.bbbbbb", &late).unwrap();
            assert_eq!(c.paths(), ["TEAM.md".to_string(), format!("gone/{ID}")]);
            assert_eq!(air.read(&a).as_deref(), Some("a note\n"));
        }

        /// X127: a change of a let-go teammate's file, on top of one before,
        /// brings nothing back: not with the same central host, and not with
        /// one that never had the folder.
        #[test]
        fn a_change_of_a_let_go_teammates_file_brings_nothing_back() {
            for known in [true, false] {
                let (mut c, at) = (Central::new(), now());
                let mut book = Host::new("book.bbbbbb", authors("book", "book", &["book"]));
                let a = note("a.md");
                book.write(&a, "one\n");
                book.round_at(&mut c, at).unwrap();
                book.write(&a, "two\n");
                book.round_at(&mut c, at + 1).unwrap();
                let had = c.head.files[&a].clone();
                assert!(had.base.is_some());
                if !known { c = Central::new(); }
                c.authors.gone.insert(ID.to_string());
                let any = Shape { max_depth: 99, max_files: 99_999, aside_dir: |_| "", folds_case: false };
                let text = b"two\n".to_vec();
                let sent = encode_bundle(&check_shaped([(a.clone(), had)].into(), &any, |_| true).unwrap(), &[(sha(&text), text)].into());
                c.receive("book.bbbbbb", &sent).unwrap();
                assert_eq!(c.paths().iter().filter(|p| !p.starts_with("gone/")).collect::<Vec<_>>(), Vec::<&String>::new(), "known {known}");
            }
        }

        #[test]
        fn a_member_that_takes_the_head_before_it_hears_of_a_let_go_keeps_the_teammates_files() {
            let (mut c, at) = (Central::new(), now());
            let mut book = Host::new("book.bbbbbb", authors("book", "book", &["book"]));
            let mut air = Host::new("air.cccccc", authors("air", "book", &["book"]));
            let (a, memory) = (note("a.md"), format!("{ID}/memory/MEMORY.md"));
            book.write(&a, "a note\n");
            book.write(&memory, "# Mira\n");
            book.round_at(&mut c, at).unwrap();
            air.round_at(&mut c, at + 1).unwrap();
            // The central host hears of the let-go first; the members' logs
            // have not, so they still list Mira.
            c.authors.gone.insert(ID.to_string());
            book.round_at(&mut c, at + 2).unwrap();
            air.round_at(&mut c, at + 3).unwrap();
            for host in [&book, &air] {
                assert_eq!((host.read(&a).as_deref(), host.read(&memory).as_deref()), (Some("a note\n"), Some("# Mira\n")));
            }
            // Again, and once their logs hear of it: still there, and
            // nothing of the let-go is written to a disk.
            air.round_at(&mut c, at + 4).unwrap();
            for host in [&mut book, &mut air] {
                host.authors.gone.insert(ID.to_string());
                host.ids.clear();
            }
            book.round_at(&mut c, at + 5).unwrap();
            air.round_at(&mut c, at + 6).unwrap();
            for host in [&book, &air] {
                assert_eq!((host.read(&a).as_deref(), host.read(&memory).as_deref()), (Some("a note\n"), Some("# Mira\n")));
                assert!(!host.root().join(".shared/ws-1/gone").exists());
            }
            assert_eq!(c.paths(), [format!("gone/{ID}")]);
        }

        /// Mira's day log `first`, written on the MacBook, her home, and
        /// taken by the Air.
        fn a_log_on_two_hosts(log: &str, first: &str) -> (Central, Host, Host, u64) {
            let (mut c, at) = (Central::new(), now());
            let mut book = Host::new("book.bbbbbb", authors("book", "book", &["book"]));
            book.write(log, first);
            book.round_at(&mut c, at).unwrap();
            let mut air = Host::new("air.cccccc", authors("air", "book", &["book"]));
            air.round_at(&mut c, at + 1).unwrap();
            assert_eq!(air.read(log).as_deref(), Some(first));
            (c, book, air, at)
        }

        /// Both edit the log. The MacBook's edit, the later, reaches the
        /// central host first; then her home moves to the Air, whose edit
        /// of the older version arrives after.
        fn edit_then_move(c: &mut Central, book: &mut Host, air: &mut Host, at: u64) {
            book.round_at(c, at + 3).unwrap();
            c.authors = authors("mini", "air", &["book", "air"]);
            book.authors = authors("book", "air", &["book", "air"]);
            air.authors = authors("air", "air", &["book", "air"]);
            air.round_at(c, at + 2).unwrap();
        }

        #[test]
        fn a_day_log_written_on_two_hosts_keeps_the_lines_of_both_and_a_line_removed_on_one_comes_back() {
            let log = format!("{ID}/memory/log/{}.md", day_ago(now(), 0));
            let (mut c, mut book, mut air, at) = a_log_on_two_hosts(&log, "- 09:00 started\n- 09:30 secret: hunter2\n");
            // The MacBook removes a line and adds one; the Air adds its own.
            book.write(&log, "- 09:00 started\n- 10:00 book's line\n");
            air.write(&log, "- 09:00 started\n- 09:30 secret: hunter2\n- 11:00 air's line\n");
            edit_then_move(&mut c, &mut book, &mut air, at);
            book.round_at(&mut c, at + 4).unwrap();
            // Merged into the MacBook's edit, the later: each line only the
            // Air has goes after the line it followed there.
            let both = "- 09:00 started\n- 09:30 secret: hunter2\n- 11:00 air's line\n- 10:00 book's line\n";
            assert_eq!(book.read(&log).as_deref(), Some(both));
            assert_eq!(air.read(&log).as_deref(), Some(both));
            assert!(c.paths().iter().all(|p| !p.contains("/conflicts/")), "nothing set aside: {:?}", c.paths());
        }

        #[test]
        fn a_day_log_past_the_merges_line_cap_is_set_aside_not_merged() {
            let log = format!("{ID}/memory/log/{}.md", day_ago(now(), 0));
            let long: String = (0..5_001).map(|n| format!("- line {n}\n")).collect();
            let (mut c, mut book, mut air, at) = a_log_on_two_hosts(&log, &long);
            book.write(&log, &format!("{long}- book's line\n"));
            air.write(&log, &format!("{long}- air's line\n"));
            edit_then_move(&mut c, &mut book, &mut air, at);
            let copies: Vec<String> = c.paths().into_iter().filter(|p| p.starts_with(&format!("{ID}/conflicts/"))).collect();
            assert_eq!(copies.len(), 1, "{:?}", c.paths());
            assert_eq!(c.head.files[&log].blob, Some(sha(format!("{long}- book's line\n").as_bytes())), "the later edit is kept whole");
        }

        /// A purge of `path` through its version in the central host's head,
        /// carried out on the head and store as the central host does.
        fn purge(c: &mut Central, path: &str) {
            let through = c.head.files[path].stamp.clone();
            c.purges = Purges::new([crate::synced_folder::Purge::new("team", WS, path, through)]);
            c.store.purge(&mut c.head, &c.purges, &BTreeSet::new()).unwrap();
        }

        /// A team folder keeps no days' copies, so a purge has none to take
        /// the file out of: the file leaves the home's disk, the round goes
        /// through, and the next note reaches the central host.
        #[test]
        fn a_purge_removes_the_file_from_a_team_folder_and_its_round_goes_through() {
            let mut c = Central::new();
            let mut book = Host::new("book.bbbbbb", authors("book", "book", &["book"]));
            let secret = note("secret.md");
            book.write(&secret, "a secret\n");
            book.round(&mut c).unwrap();
            purge(&mut c, &secret);
            book.round(&mut c).unwrap();
            assert_eq!(book.read(&secret), None);
            book.write(&note("after.md"), "after\n");
            book.round(&mut c).unwrap();
            assert_eq!(c.paths(), [note("after.md")]);
        }

        /// A file every host has is purged, and its teammate's home, which
        /// has not heard of it, changes the file, once or again after a
        /// round that was cut short: it comes back nowhere, and the home's
        /// own copy goes.
        #[test]
        fn a_purged_team_file_changed_by_a_home_that_has_not_heard_comes_back_on_no_host() {
            for twice in [false, true] {
                let (mut c, at) = (Central::new(), now());
                let mut book = Host::new("book.bbbbbb", authors("book", "book", &["book"]));
                let mut air = Host::new("air.cccccc", authors("air", "book", &["book"]));
                let secret = note("secret.md");
                book.write(&secret, "v1\n");
                book.round_at(&mut c, at).unwrap();
                air.round_at(&mut c, at + 1).unwrap();
                assert_eq!(air.read(&secret).as_deref(), Some("v1\n"));
                purge(&mut c, &secret);
                book.unheard = true;
                book.write(&secret, "v2\n");
                if twice {
                    book.cut = true;
                    book.round_at(&mut c, at + 2).unwrap();
                    book.cut = false;
                    assert_eq!(book.read(&secret).as_deref(), Some("v2\n"), "the round was cut short");
                    book.write(&secret, "v3\n");
                }
                for at in [at + 3, at + 5] {
                    book.round_at(&mut c, at).unwrap();
                    air.round_at(&mut c, at + 1).unwrap();
                    assert_eq!((c.paths(), book.read(&secret), air.read(&secret)), (vec![], None, None), "changed twice: {twice}");
                    // Heard of by the second round.
                    book.unheard = false;
                }
            }
        }

        /// A file a purge reaches that this host's record names no version
        /// of, such as one put back from a backup, leaves the team folder
        /// too, and the round goes through.
        #[test]
        fn a_purge_removes_a_team_file_no_version_is_known_of_and_its_round_goes_through() {
            let mut c = Central::new();
            let mut air = Host::new("air.cccccc", authors("air", "book", &["book"]));
            let mut book = Host::new("book.bbbbbb", authors("book", "book", &["book"]));
            let secret = note("secret.md");
            air.write(&secret, "a secret\n");
            book.write(&secret, "a secret\n");
            book.round(&mut c).unwrap();
            purge(&mut c, &secret);
            air.round(&mut c).unwrap();
            assert_eq!(air.read(&secret), None);
        }

        /// A `MEMORY.md` the head has seen with text, cleared on the home
        /// with a stamp before another host's edit, which reaches the
        /// central host first. The clear loses, and holds nothing to keep:
        /// the edit is taken and nothing is set aside or marked. A local
        /// text that is not empty and loses is still set aside, as before.
        #[test]
        fn an_empty_text_that_loses_is_not_set_aside() {
            let memory = format!("{ID}/memory/MEMORY.md");
            for (local, aside) in [("", false), ("- book's line\n", true)] {
                let mut c = Central::new();
                let mut air = Host::new("air.cccccc", authors("air", "book", &["book"]));
                let mut book = Host::new("book.bbbbbb", authors("book", "book", &["book"]));
                let at = now();
                book.write(&memory, "- Prefers short PRs.\n");
                book.round_at(&mut c, at).unwrap();
                air.round_at(&mut c, at).unwrap();
                book.write(&memory, local);
                air.write(&memory, "- air's edit\n");
                air.round_at(&mut c, at + 2_000).unwrap();
                book.round_at(&mut c, at + 1_000).unwrap();
                let copies: Vec<String> = c.paths().into_iter().filter(|p| p.starts_with(&format!("{ID}/conflicts/"))).collect();
                assert_eq!(copies.len(), usize::from(aside), "{local:?}: {:?}", c.paths());
                let text = book.read(&memory).unwrap();
                assert!(text.ends_with("- air's edit\n"), "{local:?}: {text:?}");
                assert_eq!(text.contains("Changed on two hosts"), aside, "{local:?}: {text:?}");
            }
        }

        /// The chat-start race: the home makes an empty `MEMORY.md` the head
        /// never saw, stamped after another host's text of it. The empty
        /// file is no file at all, not an edit: it is not offered, and the
        /// text is written over it with nothing set aside and no mark.
        #[test]
        fn an_empty_memory_md_the_head_never_saw_is_no_edit_and_the_incoming_text_is_written_over_it() {
            let memory = format!("{ID}/memory/MEMORY.md");
            let mut c = Central::new();
            let mut air = Host::new("air.cccccc", authors("air", "book", &["book"]));
            let mut book = Host::new("book.bbbbbb", authors("book", "book", &["book"]));
            let at = now();
            air.write(&memory, "- Prefers short PRs.\n");
            air.round_at(&mut c, at).unwrap();
            book.write(&memory, "");
            book.round_at(&mut c, at + 1_000).unwrap();
            assert_eq!(c.paths(), [memory.clone()]);
            assert_eq!(book.read(&memory).as_deref(), Some("- Prefers short PRs.\n"));
        }

        /// Item 14's race: the Air's `MEMORY.md` is in the head when the
        /// home's round reads a disk without one, and a chat start on the
        /// home, with team sync on, runs before that round takes the head.
        /// The Air's text ends on every host: the chat start makes no empty
        /// file for the round to keep and then offer over it.
        #[test]
        fn a_chat_start_between_the_homes_read_and_its_take_loses_no_memory_md_text() {
            let memory = format!("{ID}/memory/MEMORY.md");
            let mut c = Central::new();
            let mut air = Host::new("air.cccccc", authors("air", "book", &["book"]));
            let mut book = Host::new("book.bbbbbb", authors("book", "book", &["book"]));
            let at = now();
            air.write(&memory, "- air's text\n");
            air.round_at(&mut c, at).unwrap();
            let chat_start = |team: &Path| crate::team_memory::ensure_on(&team.join(ID), &team.join(".shared").join(WS), true).unwrap();
            book.round_with(&mut c, at + 1_000, chat_start).unwrap();
            book.round_at(&mut c, at + 2_000).unwrap();
            air.round_at(&mut c, at + 3_000).unwrap();
            assert_eq!(c.head.files[&memory].blob, Some(sha(b"- air's text\n")));
            for host in [&book, &air] {
                assert_eq!(host.read(&memory).as_deref(), Some("- air's text\n"));
            }
        }

        /// The user saves an edit on the home after its round read the
        /// disk and before it takes the head, which brings the Air's edit
        /// of the same text. The round keeps the user's edit, at the version
        /// it read; the next round offers it on top of that version, so the
        /// two edits meet as any two do: the later wins and the other is set
        /// aside. Both texts are on every host.
        #[test]
        fn an_edit_saved_between_a_rounds_read_and_its_take_meets_the_incoming_edit_and_neither_is_lost() {
            let memory = format!("{ID}/memory/MEMORY.md");
            let mut c = Central::new();
            let mut air = Host::new("air.cccccc", authors("air", "book", &["book"]));
            let mut book = Host::new("book.bbbbbb", authors("book", "book", &["book"]));
            let at = now();
            book.write(&memory, "- v0\n");
            book.round_at(&mut c, at).unwrap();
            air.round_at(&mut c, at).unwrap();
            air.write(&memory, "- air's edit\n");
            air.round_at(&mut c, at + 1_000).unwrap();
            let save = |team: &Path| std::fs::write(team.join(format!("{ID}/memory/MEMORY.md")), "- book's edit\n").unwrap();
            book.round_with(&mut c, at + 2_000, save).unwrap();
            book.round_at(&mut c, at + 3_000).unwrap();
            air.round_at(&mut c, at + 4_000).unwrap();
            book.round_at(&mut c, at + 5_000).unwrap();
            assert_eq!(c.head.files[&memory].blob, Some(sha(b"- book's edit\n")));
            let copies: Vec<String> = c.paths().into_iter().filter(|p| p.starts_with(&format!("{ID}/conflicts/"))).collect();
            assert_eq!(copies.len(), 1, "{:?}", c.paths());
            for host in [&book, &air] {
                let text = host.read(&memory).unwrap();
                assert!(text.starts_with("> **Changed on two hosts.**") && text.ends_with("- book's edit\n"), "{text:?}");
                assert_eq!(host.read(&copies[0]).as_deref(), Some("- air's edit\n"));
            }
        }

        /// A `MEMORY.md` the head has seen with text, cleared on the home
        /// after an edit on another host: the clear is an edit, the later
        /// stamp wins, and the other host's edit is set aside as ever.
        #[test]
        fn a_memory_md_the_head_saw_cleared_after_an_edit_elsewhere_wins_and_the_edit_is_set_aside() {
            let memory = format!("{ID}/memory/MEMORY.md");
            let mut c = Central::new();
            let mut air = Host::new("air.cccccc", authors("air", "book", &["book"]));
            let mut book = Host::new("book.bbbbbb", authors("book", "book", &["book"]));
            let at = now();
            book.write(&memory, "- Prefers short PRs.\n");
            book.round_at(&mut c, at).unwrap();
            air.round_at(&mut c, at).unwrap();
            air.write(&memory, "- air's edit\n");
            air.round_at(&mut c, at + 1_000).unwrap();
            book.write(&memory, "");
            book.round_at(&mut c, at + 2_000).unwrap();
            assert_eq!(c.head.files[&memory].blob, Some(sha(b"")));
            let copies: Vec<Option<Blob>> = c.head.files.iter().filter(|(p, _)| p.starts_with(&format!("{ID}/conflicts/"))).map(|(_, v)| v.blob).collect();
            assert_eq!(copies, [Some(sha(b"- air's edit\n"))]);
            assert!(book.read(&memory).unwrap().starts_with("> **Changed on two hosts.**"), "{:?}", book.read(&memory));
        }

        /// A file a purge reaches that cannot be removed stops the round,
        /// and the error names the team folder, not the wiki.
        #[test]
        fn a_purge_that_cannot_remove_a_team_file_says_it_stops_the_team_folder() {
            use std::os::unix::fs::PermissionsExt;
            let mut c = Central::new();
            let mut book = Host::new("book.bbbbbb", authors("book", "book", &["book"]));
            let secret = note("secret.md");
            book.write(&secret, "a secret\n");
            book.round(&mut c).unwrap();
            purge(&mut c, &secret);
            let notes = book.root().join(ID).join("notes");
            std::fs::set_permissions(&notes, std::fs::Permissions::from_mode(0o500)).unwrap();
            let err = book.round(&mut c).unwrap_err();
            std::fs::set_permissions(&notes, std::fs::Permissions::from_mode(0o700)).unwrap();
            assert_eq!(format!("{err:#}"), "a purge cannot remove a page, so this team folder stops syncing until it can: a file of the team folder cannot be removed");
        }

        #[test]
        fn the_folders_step_makes_every_folder_of_the_list_and_no_file() {
            let team = tempfile::tempdir().unwrap();
            ensure_folders(team.path(), WS, &[ID.to_string()]).unwrap();
            let mut found = vec![];
            let mut stack = vec![team.path().to_path_buf()];
            while let Some(dir) = stack.pop() {
                for e in std::fs::read_dir(dir).unwrap().flatten() {
                    let rel = e.path().strip_prefix(team.path()).unwrap().display().to_string();
                    assert!(e.file_type().unwrap().is_dir(), "{rel} is no folder");
                    found.push(rel);
                    stack.push(e.path());
                }
            }
            found.sort();
            let want = [
                ".shared",
                ".shared/ws-1",
                ".shared/ws-1/conflicts",
                ".shared/ws-1/history",
                "5f2a9c1e7b3d",
                "5f2a9c1e7b3d/conflicts",
                "5f2a9c1e7b3d/memory",
                "5f2a9c1e7b3d/memory/history",
                "5f2a9c1e7b3d/memory/log",
                "5f2a9c1e7b3d/memory/notes",
                "5f2a9c1e7b3d/notes",
                "5f2a9c1e7b3d/plans",
            ];
            assert_eq!(found, want);
            // A link where a folder goes is not made through.
            let other = tempfile::tempdir().unwrap();
            let team = tempfile::tempdir().unwrap();
            std::fs::create_dir(team.path().join(ID)).unwrap();
            std::os::unix::fs::symlink(other.path(), team.path().join(ID).join("notes")).unwrap();
            assert!(ensure_folders(team.path(), WS, &[ID.to_string()]).is_err());
            assert_eq!(std::fs::read_dir(other.path()).unwrap().count(), 0);
        }
    }
}
