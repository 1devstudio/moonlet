//! A teammate's memory (X133): files in `<its folder>/memory`. `MEMORY.md`
//! holds its own notes and `TEAM.md` the team's, both short and given to
//! every new chat; `log/<day>.md` is what happened, written as it works;
//! `notes/` are topic notes read when the topic comes up; `history/<day>/`
//! keeps the file of each night before it was gone through.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use moonlet_proto::types::{MemoryFile, MemoryHit, MemoryOverview};

/// The most characters of `MEMORY.md` and of `TEAM.md`: kept short on
/// purpose, since every new chat starts with them.
pub const LIMIT: usize = 2_500;
/// The nights of history kept.
pub const NIGHTS_KEPT: usize = 30;
/// The hour of the night, in the host's time, memory is gone through.
pub const NIGHT_HOUR: i64 = 3;
/// The most of a day's log given to a new chat.
const LOG_SHOWN: usize = 4_000;
const OWN: &str = "MEMORY.md";
const TEAM: &str = "TEAM.md";

fn memory(dir: &Path) -> PathBuf {
    dir.join("memory")
}

/// The most of a memory file that is read.
const READ_MOST: u64 = 1024 * 1024;

/// `root/rel` when it stays inside `root`: `rel` names no parent folder,
/// and neither `root` nor any folder or file on the way is a link. The
/// teammate writes in its own folder, so a link there is the teammate's,
/// and the daemon, which reads and writes as the user, follows none.
fn confined(root: &Path, rel: &str) -> Result<PathBuf> {
    let named = !rel.is_empty() && !rel.starts_with('/') && rel.split('/').all(|part| !part.is_empty() && part != "." && part != ".." && !part.contains('\\'));
    if !named {
        bail!("{rel} is no memory file");
    }
    let is_link = |p: &Path| std::fs::symlink_metadata(p).is_ok_and(|m| m.file_type().is_symlink());
    let mut at = root.to_path_buf();
    if is_link(&at) {
        bail!("{rel} is no memory file");
    }
    let parts: Vec<&str> = rel.split('/').collect();
    for (n, part) in parts.iter().enumerate() {
        at.push(part);
        let folder_expected = n + 1 < parts.len();
        match std::fs::symlink_metadata(&at) {
            Ok(m) if m.file_type().is_symlink() || (folder_expected && !m.is_dir()) => bail!("{rel} is no memory file"),
            _ => {}
        }
    }
    Ok(at)
}

/// The text of `root/rel`; none when it is missing, a link, or no file.
fn read_in(root: &Path, rel: &str) -> Option<String> {
    use std::io::Read;
    use std::os::unix::fs::OpenOptionsExt;
    let file = confined(root, rel).ok()?;
    // The last part is not followed either, whatever happened since the look.
    let f = std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW).open(&file).ok()?;
    if !f.metadata().ok()?.is_file() {
        return None;
    }
    let mut text = String::new();
    f.take(READ_MOST).read_to_string(&mut text).ok()?;
    Some(text)
}

fn read_or_empty(root: &Path, rel: &str) -> String {
    read_in(root, rel).unwrap_or_default()
}

/// Writes `root/rel`, making its folders. A link anywhere on the way, or
/// where the file is, is refused; the text goes through a new file beside
/// it, moved into place, so even a link put there since is replaced and
/// never written through.
fn write(root: &Path, rel: &str, text: &str) -> Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let file = confined(root, rel)?;
    let parent = file.parent().context("no folder")?;
    std::fs::create_dir_all(root)?;
    // Folder by folder below the root, each looked at before the next is made.
    let mut at = root.to_path_buf();
    for part in rel.split('/').take(rel.split('/').count() - 1) {
        at.push(part);
        if std::fs::symlink_metadata(&at).is_err() {
            std::fs::create_dir(&at)?;
        }
    }
    confined(root, rel)?;
    let tmp = parent.join(format!(".{}.tmp", uuid::Uuid::new_v4().simple()));
    let mut f = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).custom_flags(libc::O_NOFOLLOW).open(&tmp)?;
    let done = f.write_all(text.as_bytes()).and_then(|_| f.sync_all()).and_then(|_| std::fs::rename(&tmp, &file));
    if done.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    Ok(done?)
}

/// Makes the memory folder of the teammate whose folder is `dir`, with an
/// empty `MEMORY.md` when it has none and the team's `TEAM.md` as `shared`
/// has it.
pub fn ensure(dir: &Path, shared: &Path) -> Result<()> {
    let m = memory(dir);
    std::fs::create_dir_all(dir)?;
    for sub in ["log", "notes", "history"] {
        // A link where a folder belongs is refused, not followed.
        let folder = confined(&m, sub)?;
        if !folder.is_dir() {
            if std::fs::symlink_metadata(&m).is_err() {
                std::fs::create_dir(&m)?;
            }
            std::fs::create_dir(&folder)?;
        }
    }
    if read_in(&m, OWN).is_none() {
        write(&m, OWN, "")?;
    }
    write(&m, TEAM, &read_or_empty(shared, TEAM))
}

/// A file of the memory folder as the app names it: `MEMORY.md`,
/// `log/2026-12-04.md`, `history/2026-12-04/MEMORY.md`.
fn named(path: &str) -> Result<()> {
    if !path.ends_with(".md") {
        bail!("{path} is no memory file");
    }
    Ok(())
}

/// The text of memory file `path`.
pub fn read(dir: &Path, path: &str) -> Result<String> {
    named(path)?;
    confined(&memory(dir), path)?;
    read_in(&memory(dir), path).with_context(|| format!("no memory file {path}"))
}

/// The `.md` files of folder `sub` of the memory folder `m`, by name, with
/// their sizes in characters.
fn md_files(m: &Path, sub: &str) -> Vec<(String, usize)> {
    let Ok(folder) = confined(m, sub) else { return Vec::new() };
    let mut out: Vec<(String, usize)> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_str()?.to_string();
            let text = name.ends_with(".md").then(|| read_in(m, &format!("{sub}/{name}")))??;
            Some((name, text.chars().count()))
        })
        .collect();
    out.sort();
    out
}

/// The nights whose `MEMORY.md` is kept, newest first.
pub fn nights(dir: &Path) -> Vec<String> {
    let m = memory(dir);
    let mut days: Vec<String> = confined(&m, "history")
        .and_then(|folder| Ok(std::fs::read_dir(folder)?))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.file_name().to_str().map(str::to_string))
        .filter(|day| read_in(&m, &format!("history/{day}/{OWN}")).is_some())
        .collect();
    days.sort();
    days.reverse();
    days
}

/// What the Memory tab lists.
pub fn overview(dir: &Path) -> MemoryOverview {
    let m = memory(dir);
    let file = |path: String, chars: usize, limit: Option<usize>| MemoryFile { path, chars, limit };
    let mut logs: Vec<MemoryFile> = md_files(&m, "log").into_iter().map(|(n, c)| file(format!("log/{n}"), c, None)).collect();
    logs.reverse();
    let nights = nights(dir);
    MemoryOverview {
        files: [OWN, TEAM].into_iter().map(|n| file(n.to_string(), read_or_empty(&m, n).chars().count(), Some(LIMIT))).collect(),
        logs,
        notes: md_files(&m, "notes").into_iter().map(|(n, c)| file(format!("notes/{n}"), c, None)).collect(),
        last_night: nights.first().map(|day| read_or_empty(&m, &format!("history/{day}/{OWN}"))),
        nights,
    }
}

fn short_enough(text: &str) -> Result<()> {
    let chars = text.chars().count();
    if chars > LIMIT {
        bail!("{chars} characters; {LIMIT} at most, so shorten it first");
    }
    Ok(())
}

/// The user's edit of the teammate's `MEMORY.md`.
pub fn write_own(dir: &Path, text: &str) -> Result<()> {
    short_enough(text)?;
    write(&memory(dir), OWN, text)
}

/// Keeps the teammate's `MEMORY.md` as night `day`'s, and only the last
/// [`NIGHTS_KEPT`] nights.
pub fn snapshot(dir: &Path, day: &str) -> Result<()> {
    let m = memory(dir);
    write(&m, &format!("history/{day}/{OWN}"), &read_or_empty(&m, OWN))?;
    for old in nights(dir).into_iter().skip(NIGHTS_KEPT) {
        if let Ok(folder) = confined(&m, &format!("history/{old}")) {
            let _ = std::fs::remove_dir_all(folder);
        }
    }
    Ok(())
}

/// Puts night `day`'s `MEMORY.md` back. What it replaces is kept as
/// `today`'s night first, unless today already has one, so nothing is lost.
pub fn restore(dir: &Path, day: &str, today: &str) -> Result<()> {
    let m = memory(dir);
    let kept = read_in(&m, &format!("history/{day}/{OWN}")).with_context(|| format!("no night {day}"))?;
    if read_in(&m, &format!("history/{today}/{OWN}")).is_none() {
        snapshot(dir, today)?;
    }
    write(&m, OWN, &kept)
}

/// The facts a day's log notes for the whole team: its lines that start
/// with `TEAM:`.
pub fn team_facts(log: &str) -> Vec<String> {
    log.lines()
        .filter_map(|l| l.trim().trim_start_matches(['-', '*', ' ']).strip_prefix("TEAM:"))
        .map(|f| f.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|f| !f.is_empty())
        .collect()
}

/// The team's `TEAM.md` with `facts` (each with who noted it) added, one a
/// line as `- <fact> (from <name>)`. A fact already there is not added
/// again, and when the file would pass [`LIMIT`] the oldest lines that
/// teammates noted go first; the user's own lines stay.
pub fn rebuild_team(current: &str, facts: &[(String, String)]) -> String {
    let mut lines: Vec<String> = current.lines().map(str::to_string).collect();
    for (name, fact) in facts {
        if !lines.iter().any(|l| l.contains(fact.as_str())) {
            lines.push(format!("- {fact} (from {name})"));
        }
    }
    let noted = |l: &str| l.starts_with("- ") && l.ends_with(')') && l.contains(" (from ") && !l.ends_with("(from you)");
    while lines.join("\n").chars().count() > LIMIT {
        let Some(oldest) = lines.iter().position(|l| noted(l)) else { break };
        lines.remove(oldest);
    }
    let mut text = lines.join("\n");
    if !text.is_empty() {
        text.push('\n');
    }
    text
}

/// The team's shared `TEAM.md` in `shared`, saved as `text`, its file of
/// before kept as night `day`'s. The user's edit is held to [`LIMIT`].
pub fn write_team(shared: &Path, text: &str, day: &str) -> Result<()> {
    short_enough(text)?;
    let night = format!("history/{day}/{TEAM}");
    if let (Some(before), None) = (read_in(shared, TEAM), read_in(shared, &night)) {
        write(shared, &night, &before)?;
    }
    write(shared, TEAM, text)
}

/// The team's shared `TEAM.md`.
pub fn team_text(shared: &Path) -> String {
    read_or_empty(shared, TEAM)
}

fn clipped(text: &str, most: usize) -> String {
    if text.chars().count() <= most {
        return text.trim_end().to_string();
    }
    format!("{}\n[… the rest is in the file]", text.chars().take(most).collect::<String>().trim_end())
}

/// What a new chat of the teammate is told of its memory: how it works,
/// and what `MEMORY.md`, `TEAM.md` and the logs of `today` and `yesterday`
/// hold.
pub fn prompt_section(dir: &Path, today: &str, yesterday: &str) -> String {
    let m = memory(dir);
    let mut out = format!(
        "\n\nYour memory is the folder `{}`. You remember nothing between chats but what is written there.\n\
         - `MEMORY.md`: your own notes, one fact a line, {LIMIT} characters at most; shorten it before adding beyond that.\n\
         - `TEAM.md`: what is true for the whole team. You do not write it: start a line of your log with `TEAM:` and it is added overnight.\n\
         - `log/<day>.md`: what happened, written as you work. Today's is `log/{today}.md`; add a line when you start, finish or learn something.\n\
         - `notes/<topic>.md`: longer notes on one topic; read one when its topic comes up.\n",
        m.display()
    );
    let mut part = |title: &str, text: String| {
        if !text.trim().is_empty() {
            out.push_str(&format!("\n{title}:\n{}\n", crate::team::quoted(&text)));
        }
    };
    part("MEMORY.md", clipped(&read_or_empty(&m, OWN), LIMIT));
    part("TEAM.md", clipped(&read_or_empty(&m, TEAM), LIMIT));
    part(&format!("log/{yesterday}.md"), clipped(&read_or_empty(&m, &format!("log/{yesterday}.md")), LOG_SHOWN));
    part(&format!("log/{today}.md"), clipped(&read_or_empty(&m, &format!("log/{today}.md")), LOG_SHOWN));
    out
}

/// Whether the teammate wrote a log on `day`.
pub fn logged(dir: &Path, day: &str) -> bool {
    !log_of(dir, day).trim().is_empty()
}

/// The log of `day`.
pub fn log_of(dir: &Path, day: &str) -> String {
    read_or_empty(&memory(dir), &format!("log/{day}.md"))
}

/// The message that has a teammate go through `day`'s log at night.
pub fn night_message(day: &str) -> String {
    format!(
        "Nightly notes\n\nGo through `memory/log/{day}.md` and update `memory/MEMORY.md`: add what stays true, drop what no longer is, \
         one fact a line, {LIMIT} characters at most. Leave the log as it is. Then answer in one line what you changed."
    )
}

/// The day whose night is due at `now`, `offset_s` seconds east of UTC:
/// today, during the hour of the night, unless `done` is today already.
pub fn night_due(now: u64, offset_s: i64, done: Option<&str>) -> Option<String> {
    let local = (now / 1000) as i64 + offset_s;
    let today = crate::routines::day(now, offset_s);
    (local.rem_euclid(86_400) / 3600 == NIGHT_HOUR && done != Some(today.as_str())).then_some(today)
}

/// The lines of the teammate's memory that hold `query`, whatever its
/// case: its notes first, then the newest logs. At most `most`.
pub fn search(dir: &Path, query: &str, most: usize) -> Vec<MemoryHit> {
    let needle = query.trim().to_lowercase();
    if needle.is_empty() {
        return Vec::new();
    }
    let o = overview(dir);
    let mut hits = Vec::new();
    for f in o.files.iter().chain(&o.notes).chain(&o.logs) {
        for (n, line) in read_or_empty(&memory(dir), &f.path).lines().enumerate() {
            if line.to_lowercase().contains(&needle) {
                hits.push(MemoryHit { path: f.path.clone(), line: n + 1, text: line.trim().chars().take(240).collect() });
                if hits.len() == most {
                    return hits;
                }
            }
        }
    }
    hits
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folders() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let root = tempfile::tempdir().unwrap();
        let (dir, shared) = (root.path().join("t1"), root.path().join(".shared/w1"));
        ensure(&dir, &shared).unwrap();
        (root, dir, shared)
    }

    fn put(dir: &Path, path: &str, text: &str) {
        write(&memory(dir), path, text).unwrap();
    }

    #[test]
    fn the_memory_tab_lists_the_files_with_their_sizes() {
        let (_root, dir, shared) = folders();
        assert_eq!(overview(&dir).files, [MemoryFile { path: "MEMORY.md".into(), chars: 0, limit: Some(2_500) }, MemoryFile { path: "TEAM.md".into(), chars: 0, limit: Some(2_500) }]);
        put(&dir, "MEMORY.md", "Deploys go out on Tuesdays.\n");
        put(&dir, "log/2026-12-03.md", "Started ACME-187.\n");
        put(&dir, "log/2026-12-04.md", "Żółw\n");
        put(&dir, "notes/releases.md", "0.3 is next.\n");
        write_team(&shared, "- Staging is staging.acme.test (from you)\n", "2026-12-04").unwrap();
        ensure(&dir, &shared).unwrap();
        let o = overview(&dir);
        assert_eq!(o.files.iter().map(|f| (f.path.as_str(), f.chars)).collect::<Vec<_>>(), [("MEMORY.md", 28), ("TEAM.md", 42)]);
        // Newest log first; characters, not bytes.
        assert_eq!(o.logs.iter().map(|f| (f.path.as_str(), f.chars)).collect::<Vec<_>>(), [("log/2026-12-04.md", 5), ("log/2026-12-03.md", 18)]);
        assert_eq!(o.notes, [MemoryFile { path: "notes/releases.md".into(), chars: 13, limit: None }]);
        assert_eq!(read(&dir, "notes/releases.md").unwrap(), "0.3 is next.\n");
    }

    #[test]
    fn only_a_file_of_the_memory_folder_is_read() {
        let (root, dir, _shared) = folders();
        std::fs::write(root.path().join("secret.md"), "token").unwrap();
        for path in ["../secret.md", "/etc/hosts.md", "log/../../secret.md", "MEMORY.txt", "", "log//x.md", "./MEMORY.md"] {
            assert_eq!(read(&dir, path).unwrap_err().to_string(), format!("{path} is no memory file"), "{path}");
        }
        std::os::unix::fs::symlink(root.path().join("secret.md"), memory(&dir).join("notes/link.md")).unwrap();
        assert_eq!(read(&dir, "notes/link.md").unwrap_err().to_string(), "notes/link.md is no memory file");
    }

    /// Security review 2026-12-04: the teammate writes in its own folder,
    /// so it can put links there; the daemon reads and writes through none.
    #[test]
    fn a_link_in_the_memory_folder_is_never_read_or_written_through() {
        use std::os::unix::fs::symlink;
        let (root, dir, shared) = folders();
        let outside = root.path().join("outside");
        std::fs::create_dir_all(outside.join("2026-12-03")).unwrap();
        std::fs::write(outside.join("secret.md"), "token\n").unwrap();
        std::fs::write(outside.join("MEMORY.md"), "the user's own file\n").unwrap();
        std::fs::write(outside.join("2026-12-03/MEMORY.md"), "token\n").unwrap();
        let m = memory(&dir);

        // Files that are links: not listed, not searched, not told to a chat.
        symlink(outside.join("secret.md"), m.join("log/2026-12-04.md")).unwrap();
        symlink(outside.join("secret.md"), m.join("notes/topic.md")).unwrap();
        // A night that is a link to a folder elsewhere.
        symlink(outside.join("2026-12-03"), m.join("history/2026-12-03")).unwrap();
        let o = overview(&dir);
        assert_eq!((o.logs, o.notes, o.nights, o.last_night), (vec![], vec![], vec![], None));
        assert_eq!(search(&dir, "token", 10), []);
        assert!(!prompt_section(&dir, "2026-12-04", "2026-12-03").contains("token"));
        assert!(!logged(&dir, "2026-12-04"));
        assert!(restore(&dir, "2026-12-03", "2026-12-04").is_err());

        // MEMORY.md and TEAM.md as links: a write replaces the link and
        // leaves what it pointed at alone.
        std::fs::remove_file(m.join("MEMORY.md")).unwrap();
        symlink(outside.join("MEMORY.md"), m.join("MEMORY.md")).unwrap();
        assert_eq!(overview(&dir).files[0].chars, 0, "a link reads as nothing");
        assert!(read(&dir, "MEMORY.md").is_err());
        std::fs::remove_file(m.join("TEAM.md")).unwrap();
        symlink(outside.join("MEMORY.md"), m.join("TEAM.md")).unwrap();
        // A link is no memory file, so nothing is written where it points.
        assert!(write_own(&dir, "A note.\n").is_err());
        assert!(ensure(&dir, &shared).is_err());
        assert_eq!(std::fs::read_to_string(outside.join("MEMORY.md")).unwrap(), "the user's own file\n");

        // A folder that is a link: nothing is made or written beyond it.
        std::fs::remove_dir_all(m.join("log")).unwrap();
        symlink(&outside, m.join("log")).unwrap();
        assert!(ensure(&dir, &shared).is_err());
        assert_eq!(overview(&dir).logs, []);
        std::fs::remove_dir_all(m.join("history")).unwrap();
        symlink(&outside, m.join("history")).unwrap();
        assert!(snapshot(&dir, "2026-12-05").is_err());
        assert!(!outside.join("2026-12-05").exists());

        // The memory folder itself a link.
        let other = root.path().join("t2");
        std::fs::create_dir_all(&other).unwrap();
        symlink(&outside, other.join("memory")).unwrap();
        assert!(ensure(&other, &shared).is_err());
        assert!(write_own(&other, "A note.\n").is_err());
        assert_eq!(overview(&other).files[0].chars, 0);
        assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 3, "nothing was added outside");
    }

    #[test]
    fn the_users_edit_is_kept_short() {
        let (_root, dir, _shared) = folders();
        write_own(&dir, "One fact.\n").unwrap();
        assert_eq!(read(&dir, "MEMORY.md").unwrap(), "One fact.\n");
        assert_eq!(write_own(&dir, &"x".repeat(2_501)).unwrap_err().to_string(), "2501 characters; 2500 at most, so shorten it first");
        assert_eq!(read(&dir, "MEMORY.md").unwrap(), "One fact.\n");
    }

    #[test]
    fn a_night_is_kept_and_put_back_without_losing_what_it_replaces() {
        let (_root, dir, _shared) = folders();
        write_own(&dir, "Before the night.\n").unwrap();
        snapshot(&dir, "2026-12-03").unwrap();
        write_own(&dir, "After the night.\n").unwrap();
        let o = overview(&dir);
        assert_eq!((o.nights, o.last_night.as_deref()), (vec!["2026-12-03".to_string()], Some("Before the night.\n")));
        restore(&dir, "2026-12-03", "2026-12-04").unwrap();
        assert_eq!(read(&dir, "MEMORY.md").unwrap(), "Before the night.\n");
        assert_eq!(read(&dir, "history/2026-12-04/MEMORY.md").unwrap(), "After the night.\n");
        assert_eq!(nights(&dir), ["2026-12-04", "2026-12-03"]);
        assert_eq!(restore(&dir, "2026-01-01", "2026-12-04").unwrap_err().to_string(), "no night 2026-01-01");
    }

    #[test]
    fn thirty_nights_are_kept() {
        let (_root, dir, _shared) = folders();
        for d in 1..=31 {
            snapshot(&dir, &format!("2026-10-{d:02}")).unwrap();
        }
        let kept = nights(&dir);
        assert_eq!((kept.len(), kept[0].as_str(), kept[29].as_str()), (30, "2026-10-31", "2026-10-02"));
    }

    #[test]
    fn the_teams_file_is_rebuilt_from_what_the_logs_note_for_the_team() {
        let log = "Started ACME-187.\nTEAM: Staging is  staging.acme.test\n- TEAM: Deploys go out on Tuesdays\nteam: not this\nTEAM:\n";
        assert_eq!(team_facts(log), ["Staging is staging.acme.test", "Deploys go out on Tuesdays"]);
        let facts = vec![("Mira".to_string(), "Staging is staging.acme.test".to_string()), ("Quinn".to_string(), "Tests run with pnpm check".to_string())];
        let first = rebuild_team("- Ship small PRs (from you)\n", &facts);
        assert_eq!(first, "- Ship small PRs (from you)\n- Staging is staging.acme.test (from Mira)\n- Tests run with pnpm check (from Quinn)\n");
        assert_eq!(rebuild_team(&first, &facts), first, "a fact is added once");
        // Over the limit the oldest teammates' lines go; the user's stay.
        let long = vec![("Mira".to_string(), "y".repeat(2_440))];
        assert_eq!(rebuild_team(&first, &long), format!("- Ship small PRs (from you)\n- {} (from Mira)\n", "y".repeat(2_440)));
    }

    #[test]
    fn the_teams_file_keeps_the_night_before_an_edit() {
        let (_root, _dir, shared) = folders();
        write_team(&shared, "First.\n", "2026-12-04").unwrap();
        write_team(&shared, "Second.\n", "2026-12-04").unwrap();
        write_team(&shared, "Third.\n", "2026-12-04").unwrap();
        assert_eq!(team_text(&shared), "Third.\n");
        assert_eq!(std::fs::read_to_string(shared.join("history/2026-12-04/TEAM.md")).unwrap(), "First.\n");
        assert!(write_team(&shared, &"x".repeat(2_501), "2026-12-04").is_err());
    }

    #[test]
    fn a_new_chat_is_told_its_memory_quoted() {
        let (_root, dir, shared) = folders();
        let none = prompt_section(&dir, "2026-12-04", "2026-12-03");
        assert!(none.contains("Today's is `log/2026-12-04.md`") && !none.contains("MEMORY.md:\n"), "{none}");
        write_own(&dir, "Deploys go out on Tuesdays.\n").unwrap();
        write_team(&shared, "- Ship small PRs (from you)\n", "2026-12-04").unwrap();
        ensure(&dir, &shared).unwrap();
        put(&dir, "log/2026-12-03.md", "Started ACME-187.\n");
        let told = prompt_section(&dir, "2026-12-04", "2026-12-03");
        assert!(
            told.ends_with("\nMEMORY.md:\n> Deploys go out on Tuesdays.\n\nTEAM.md:\n> - Ship small PRs (from you)\n\nlog/2026-12-03.md:\n> Started ACME-187.\n"),
            "{told}"
        );
    }

    #[test]
    fn the_night_is_due_once_in_its_hour() {
        // 2026-12-04 08:00 UTC, in UTC: 03:00 is five hours before.
        let three = 1_796_371_200_000 - 5 * 3_600_000;
        assert_eq!(night_due(three, 0, None).as_deref(), Some("2026-12-04"));
        assert_eq!(night_due(three + 59 * 60_000, 0, Some("2026-12-03")).as_deref(), Some("2026-12-04"));
        assert_eq!(night_due(three, 0, Some("2026-12-04")), None, "done already");
        assert_eq!(night_due(three - 1, 0, None), None, "before three");
        assert_eq!(night_due(three + 3_600_000, 0, None), None, "after four");
        // One hour east, three at night is 02:00 UTC.
        assert_eq!(night_due(three - 3_600_000, 3600, None).as_deref(), Some("2026-12-04"));
        assert_eq!(night_message("2026-12-03"), "Nightly notes\n\nGo through `memory/log/2026-12-03.md` and update `memory/MEMORY.md`: add what stays true, drop what no longer is, one fact a line, 2500 characters at most. Leave the log as it is. Then answer in one line what you changed.");
    }

    #[test]
    fn search_finds_lines_whatever_their_case() {
        let (_root, dir, _shared) = folders();
        write_own(&dir, "Deploys go out on Tuesdays.\n").unwrap();
        put(&dir, "notes/releases.md", "0.3 is next.\nThe deploy takes ten minutes.\n");
        put(&dir, "log/2026-12-04.md", "Asked Quinn about the DEPLOY.\n");
        let hits = search(&dir, " deploy ", 10);
        assert_eq!(
            hits.iter().map(|h| (h.path.as_str(), h.line, h.text.as_str())).collect::<Vec<_>>(),
            [("MEMORY.md", 1, "Deploys go out on Tuesdays."), ("notes/releases.md", 2, "The deploy takes ten minutes."), ("log/2026-12-04.md", 1, "Asked Quinn about the DEPLOY.")]
        );
        assert_eq!(search(&dir, "deploy", 2).len(), 2);
        assert_eq!(search(&dir, "  ", 10), []);
    }
}
