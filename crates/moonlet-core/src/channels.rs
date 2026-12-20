//! Feature channels (X145): workspace-level conversations between the user
//! and some of the workspace's teammates, kept under `team/.channels/`.

use std::path::PathBuf;
use std::sync::Mutex;

use anyhow::{Context, Result, bail};
use moonlet_proto::methods::{ChannelCreate, ChannelPost};
use moonlet_proto::types::{Author, Channel, ChannelState, Post, PostKind};

/// The most bytes of a post's text.
pub const POST_MAX: usize = 16 * 1024;

/// The most characters of a channel's name.
pub const NAME_MAX: usize = 60;

/// One channel and its posts, oldest first.
struct Held {
    channel: Channel,
    posts: Vec<Post>,
}

/// Every channel of this host, each in `<root>/<workspace>/<id>/` as
/// `channel.json` and `posts.jsonl`.
pub struct Channels {
    root: PathBuf,
    held: Mutex<Vec<Held>>,
}

impl Channels {
    /// Reads every channel under `root`; one that cannot be read is left out.
    pub fn load(root: PathBuf) -> Self {
        let mut held = Vec::new();
        for ws in read_dirs(&root) {
            for dir in read_dirs(&ws) {
                let Some(channel) = std::fs::read(dir.join(CHANNEL_FILE)).ok().and_then(|b| serde_json::from_slice::<Channel>(&b).ok()) else {
                    continue;
                };
                let posts = read_posts(&dir.join(POSTS_FILE));
                let mut channel = channel;
                channel.last_seq = posts.last().map_or(0, |p| p.seq);
                held.push(Held { channel, posts });
            }
        }
        held.sort_by(|a, b| (a.channel.created_at, &a.channel.id).cmp(&(b.channel.created_at, &b.channel.id)));
        Channels { root, held: Mutex::new(held) }
    }

    /// Makes a channel. The caller has checked that the workspace, its
    /// projects and its teammates exist and fit.
    pub fn create(&self, req: ChannelCreate, by: Author, id: String, now: u64) -> Result<Channel> {
        let name = req.name.trim().to_string();
        if name.chars().count() > NAME_MAX {
            bail!("a channel's name is at most {NAME_MAX} characters");
        }
        let slug = slug(&name);
        if slug.is_empty() {
            bail!("a channel's name needs a letter or a digit");
        }
        if req.projects.is_empty() {
            bail!("a channel needs a project");
        }
        let mut held = self.held.lock().unwrap();
        if held.iter().any(|h| h.channel.workspace == req.workspace && h.channel.slug == slug) {
            bail!("#{slug} already exists");
        }
        let channel = Channel {
            id,
            workspace: req.workspace,
            name,
            slug,
            projects: req.projects,
            goal: req.goal.trim().to_string(),
            teammates: req.teammates,
            task: req.task.map(|t| t.trim().to_string()).filter(|t| !t.is_empty()),
            created_by: by,
            created_at: now,
            state: ChannelState::Active,
            last_seq: 0,
        };
        self.save(&channel)?;
        held.push(Held { channel: channel.clone(), posts: Vec::new() });
        Ok(channel)
    }

    /// The channels of workspace `ws`, or of every one, in the order made.
    pub fn list(&self, ws: Option<&str>) -> Vec<Channel> {
        let held = self.held.lock().unwrap();
        held.iter().filter(|h| ws.is_none_or(|ws| h.channel.workspace == ws)).map(|h| h.channel.clone()).collect()
    }

    /// Adds a post to channel `id` and gives it the next sequence number.
    pub fn post(&self, id: &str, author: Author, req: ChannelPost, post_id: String, now: u64) -> Result<Post> {
        if req.text.len() > POST_MAX {
            bail!("a post is at most 16 KiB");
        }
        if req.text.trim().is_empty() {
            bail!("a post needs text");
        }
        let kind = req.kind.unwrap_or(PostKind::Message);
        if author == Author::User && matches!(kind, PostKind::SideTalk | PostKind::System) {
            bail!("the user does not post that kind");
        }
        let mut held = self.held.lock().unwrap();
        let h = held.iter_mut().find(|h| h.channel.id == id).with_context(|| format!("no channel {id}"))?;
        let post = Post { id: post_id, channel: id.to_string(), seq: h.channel.last_seq + 1, author, kind, text: req.text, to: req.to, options: req.options, at: now };
        // The post first: a crash before the channel's file is written
        // leaves `last_seq` behind, and the load takes it from the posts.
        let dir = self.dir(&h.channel);
        append_line(&dir.join(POSTS_FILE), &serde_json::to_vec(&post)?)?;
        h.channel.last_seq = post.seq;
        h.posts.push(post.clone());
        self.save(&h.channel)?;
        Ok(post)
    }

    /// Up to `limit` posts of channel `id` before sequence number `before`
    /// (from the newest when none), of `kinds` (every kind when empty),
    /// oldest first.
    pub fn read(&self, id: &str, before: Option<u64>, kinds: &[PostKind], limit: usize) -> Result<Vec<Post>> {
        let held = self.held.lock().unwrap();
        let h = held.iter().find(|h| h.channel.id == id).with_context(|| format!("no channel {id}"))?;
        let mut page: Vec<Post> = h
            .posts
            .iter()
            .rev()
            .filter(|p| before.is_none_or(|b| p.seq < b) && (kinds.is_empty() || kinds.contains(&p.kind)))
            .take(limit)
            .cloned()
            .collect();
        page.reverse();
        Ok(page)
    }

    fn dir(&self, c: &Channel) -> PathBuf {
        self.root.join(&c.workspace).join(&c.id)
    }

    fn save(&self, c: &Channel) -> Result<()> {
        let dir = self.dir(c);
        // Every level 0700: the root, the workspace's folder and the channel's.
        for d in [&self.root, &self.root.join(&c.workspace), &dir] {
            crate::paths::ensure_private_dir(d)?;
        }
        crate::paths::write_whole(&dir.join(CHANNEL_FILE), &serde_json::to_vec_pretty(c)?, 0o600)?;
        Ok(())
    }
}

const CHANNEL_FILE: &str = "channel.json";
const POSTS_FILE: &str = "posts.jsonl";

/// The folders in `dir`, none when it cannot be read.
fn read_dirs(dir: &std::path::Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    entries.flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir())).map(|e| e.path()).collect()
}

/// The posts in `file`, oldest first. A line that cannot be read is left
/// out, and the half line a crash leaves at the end is cut off the file, so
/// the next post starts a line of its own.
fn read_posts(file: &std::path::Path) -> Vec<Post> {
    let Ok(bytes) = std::fs::read(file) else { return Vec::new() };
    let whole = bytes.iter().rposition(|b| *b == b'\n').map_or(0, |i| i + 1);
    if whole < bytes.len() {
        if let Ok(f) = std::fs::OpenOptions::new().write(true).open(file) {
            let _ = f.set_len(whole as u64).and_then(|_| f.sync_all());
        }
    }
    String::from_utf8_lossy(&bytes[..whole]).lines().filter_map(|l| serde_json::from_str(l).ok()).collect()
}

/// Adds `line` and a newline to the end of `file` (made 0600, never through
/// a link) and flushes it to the disk.
fn append_line(file: &std::path::Path, line: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let mut f = std::fs::OpenOptions::new().append(true).create(true).custom_flags(libc::O_NOFOLLOW).mode(0o600).open(file)?;
    let mut bytes = line.to_vec();
    bytes.push(b'\n');
    f.write_all(&bytes)?;
    f.sync_data()
}

/// What teammates write channel `name` as: lowercase letters, digits and
/// single hyphens, at most [`SLUG_MAX`] characters; empty when the name has
/// none of them.
pub fn slug(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars().map(|c| c.to_ascii_lowercase()) {
        if c.is_ascii_alphanumeric() {
            if out.len() == SLUG_MAX {
                break;
            }
            out.push(c);
        } else if !out.is_empty() && !out.ends_with('-') {
            if out.len() + 1 >= SLUG_MAX {
                break;
            }
            out.push('-');
        }
    }
    out.trim_end_matches('-').to_string()
}

/// The most characters of a slug.
pub const SLUG_MAX: usize = 40;

#[cfg(test)]
mod tests {
    use super::*;

    fn made(name: &str) -> ChannelCreate {
        ChannelCreate { workspace: "ws1".into(), name: name.into(), projects: vec!["p1".into()], goal: "Filter board search by state and owner.".into(), teammates: vec!["bob".into()], task: Some("SAN-3".into()) }
    }

    #[test]
    fn a_channel_keeps_what_it_was_created_with() {
        let dir = tempfile::tempdir().unwrap();
        let channels = Channels::load(dir.path().to_path_buf());
        let c = channels.create(made("Board search"), Author::User, "c1".into(), 1_000).unwrap();
        let want = Channel {
            id: "c1".into(),
            workspace: "ws1".into(),
            name: "Board search".into(),
            slug: "board-search".into(),
            projects: vec!["p1".into()],
            goal: "Filter board search by state and owner.".into(),
            teammates: vec!["bob".into()],
            task: Some("SAN-3".into()),
            created_by: Author::User,
            created_at: 1_000,
            state: ChannelState::Active,
            last_seq: 0,
        };
        assert_eq!(c, want);
        // It outlives the daemon.
        let again = Channels::load(dir.path().to_path_buf());
        assert_eq!(again.list(Some("ws1")), vec![want]);
        assert_eq!(again.list(Some("ws2")), vec![]);
    }

    #[test]
    fn a_taken_slug_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let channels = Channels::load(dir.path().to_path_buf());
        channels.create(made("Board search"), Author::User, "c1".into(), 1).unwrap();
        let err = channels.create(made("board  SEARCH!"), Author::User, "c2".into(), 2).unwrap_err();
        assert_eq!(err.to_string(), "#board-search already exists");
        // Another workspace may have it.
        let mut other = made("Board search");
        other.workspace = "ws2".into();
        channels.create(other, Author::User, "c3".into(), 3).unwrap();
    }

    #[test]
    fn a_channel_needs_a_name_and_a_project() {
        let dir = tempfile::tempdir().unwrap();
        let channels = Channels::load(dir.path().to_path_buf());
        let err = |r: Result<Channel>| r.unwrap_err().to_string();
        assert_eq!(err(channels.create(made("!!!"), Author::User, "c1".into(), 1)), "a channel's name needs a letter or a digit");
        assert_eq!(err(channels.create(made(&"a".repeat(61)), Author::User, "c1".into(), 1)), "a channel's name is at most 60 characters");
        let mut none = made("Board search");
        none.projects.clear();
        assert_eq!(err(channels.create(none, Author::User, "c1".into(), 1)), "a channel needs a project");
    }

    fn said(text: &str, kind: Option<PostKind>) -> ChannelPost {
        ChannelPost { id: "c1".into(), text: text.into(), kind, to: vec![], options: vec![] }
    }

    #[test]
    fn posts_are_read_in_sequence() {
        let dir = tempfile::tempdir().unwrap();
        let channels = Channels::load(dir.path().to_path_buf());
        channels.create(made("Board search"), Author::User, "c1".into(), 1).unwrap();
        let first = channels.post("c1", Author::User, said("@Bob build the search API", None), "p1".into(), 10).unwrap();
        assert_eq!(
            first,
            Post { id: "p1".into(), channel: "c1".into(), seq: 1, author: Author::User, kind: PostKind::Message, text: "@Bob build the search API".into(), to: vec![], options: vec![], at: 10 }
        );
        let ask = ChannelPost { options: vec!["Active tasks only".into(), "Include archived".into()], to: vec!["bob".into()], ..said("Should search include archived tasks?", Some(PostKind::Ask)) };
        assert_eq!(channels.post("c1", Author::User, ask, "p2".into(), 11).unwrap().seq, 2);
        channels.post("c1", Author::User, said("Search runs on the host.", Some(PostKind::Decision)), "p3".into(), 12).unwrap();
        assert_eq!(channels.list(None)[0].last_seq, 3);

        let seqs = |posts: Vec<Post>| posts.iter().map(|p| p.seq).collect::<Vec<_>>();
        assert_eq!(seqs(channels.read("c1", None, &[], 50).unwrap()), [1, 2, 3]);
        assert_eq!(seqs(channels.read("c1", None, &[], 2).unwrap()), [2, 3]);
        assert_eq!(seqs(channels.read("c1", Some(3), &[], 50).unwrap()), [1, 2]);
        assert_eq!(seqs(channels.read("c1", None, &[PostKind::Decision], 50).unwrap()), [3]);
        assert_eq!(seqs(channels.read("c1", None, &[PostKind::Ask, PostKind::Blocker], 50).unwrap()), [2]);
        assert_eq!(channels.read("c9", None, &[], 50).unwrap_err().to_string(), "no channel c9");

        // They outlive the daemon.
        let again = Channels::load(dir.path().to_path_buf());
        assert_eq!(seqs(again.read("c1", None, &[], 50).unwrap()), [1, 2, 3]);
        assert_eq!(again.read("c1", None, &[], 50).unwrap()[1].options, ["Active tasks only", "Include archived"]);
    }

    #[test]
    fn a_post_needs_text_of_at_most_16_kib() {
        let dir = tempfile::tempdir().unwrap();
        let channels = Channels::load(dir.path().to_path_buf());
        channels.create(made("Board search"), Author::User, "c1".into(), 1).unwrap();
        let err = |r: Result<Post>| r.unwrap_err().to_string();
        assert_eq!(err(channels.post("c1", Author::User, said(&"a".repeat(16 * 1024 + 1), None), "p1".into(), 2)), "a post is at most 16 KiB");
        assert_eq!(err(channels.post("c1", Author::User, said("  ", None), "p1".into(), 2)), "a post needs text");
        channels.post("c1", Author::User, said(&"a".repeat(16 * 1024), None), "p1".into(), 2).unwrap();
    }

    #[test]
    fn the_user_posts_no_side_talk_or_system_post() {
        let dir = tempfile::tempdir().unwrap();
        let channels = Channels::load(dir.path().to_path_buf());
        channels.create(made("Board search"), Author::User, "c1".into(), 1).unwrap();
        for kind in [PostKind::SideTalk, PostKind::System] {
            let err = channels.post("c1", Author::User, said("hi", Some(kind)), "p1".into(), 2).unwrap_err();
            assert_eq!(err.to_string(), "the user does not post that kind");
        }
    }

    #[test]
    fn a_torn_last_line_is_dropped_and_posting_goes_on() {
        let dir = tempfile::tempdir().unwrap();
        let channels = Channels::load(dir.path().to_path_buf());
        channels.create(made("Board search"), Author::User, "c1".into(), 1).unwrap();
        channels.post("c1", Author::User, said("one", None), "p1".into(), 2).unwrap();
        // A crash in the middle of the next post's line.
        let file = dir.path().join("ws1/c1/posts.jsonl");
        let mut torn = std::fs::read(&file).unwrap();
        torn.extend_from_slice(b"{\"id\":\"p2\",\"chan");
        std::fs::write(&file, torn).unwrap();

        let again = Channels::load(dir.path().to_path_buf());
        assert_eq!(again.post("c1", Author::User, said("two", None), "p3".into(), 3).unwrap().seq, 2);
        let texts = |c: &Channels| c.read("c1", None, &[], 50).unwrap().into_iter().map(|p| p.text).collect::<Vec<_>>();
        assert_eq!(texts(&Channels::load(dir.path().to_path_buf())), ["one", "two"]);
    }

    #[test]
    fn a_slug_is_made_from_any_name() {
        assert_eq!(slug("board search"), "board-search");
        assert_eq!(slug("Search filters"), "search-filters");
        assert_eq!(slug("  Wiki: sync!  "), "wiki-sync");
        assert_eq!(slug("v2 -- import CSV"), "v2-import-csv");
        assert_eq!(slug("Zażółć gęślą"), "za-g-l");
        assert_eq!(slug("!!!"), "");
        assert_eq!(slug(&"a".repeat(50)), "a".repeat(40));
        // Cut at 40, it does not end in a hyphen.
        assert_eq!(slug(&format!("{} b", "a".repeat(39))), "a".repeat(39));
    }
}
