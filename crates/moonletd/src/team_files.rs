//! The central host's side of a synced folder (X142 6c): each folder's
//! store and head, kept while the daemon runs, taking members' offers in
//! and handing its head out. Who may call, and for which folder, is the
//! daemon's to check first (`Daemon::handle_folder`).

use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::Arc;

use moonlet_core::account::Log;
use moonlet_core::synced_folder::{Blob, Head, Purges};
use moonlet_core::synced_store::{LIVE_CAP, STORE_CAP, Store};
use moonlet_core::synced_transfer::{Folder, bundle_head, receive};
use moonlet_proto::RpcError;

/// One folder as this host holds it: its store, its head, and the purges
/// last applied to them.
struct Held {
    kind: String,
    workspace: String,
    store: Store,
    head: Head,
    purged: Purges,
}

/// What the central host needs of the account for one request.
pub struct Account {
    /// The team folder, `~/.moonlet/team`.
    pub team: PathBuf,
    /// The workspace ids this host knows.
    pub workspaces: Vec<String>,
    /// The workspace's projects, for the wiki's rule for a page.
    pub projects: Vec<String>,
    pub purges: Arc<Purges>,
    /// A fork of the account's clock, taken back once the request is done.
    pub clock: Log,
}

#[derive(Default)]
pub struct TeamFolders {
    held: tokio::sync::Mutex<HashMap<(String, String), Held>>,
}

impl TeamFolders {
    /// Takes `pack`, a bundle `from` offered, into folder `kind` of
    /// `workspace`; `members` are the account's logs. Refused whole, or
    /// taken. The clock it stamps with is forked by `account` and given
    /// back to `join`, both while it holds the folders.
    pub async fn put(&self, kind: &str, workspace: &str, account: impl FnOnce() -> Account, join: impl FnOnce(&Log), from: String, members: BTreeSet<String>, pack: Vec<u8>) -> Result<(), RpcError> {
        self.with_folder(kind, workspace, account, join, move |held, a, now| {
            let is_file = |p: &str| moonlet_core::team_memory::is_wiki_page(p, &a.projects);
            let folder = Folder { kind: &held.kind, workspace: &held.workspace, is_file: &is_file, members: &members, purges: &a.purges, live_cap: LIVE_CAP, store_cap: STORE_CAP };
            let got = receive(&held.store, &mut held.head, &folder, &from, &pack, &mut a.clock, now)
                .map_err(|e| RpcError::new("invalid_params", format!("the offer was refused: {e:?}")))?;
            if !got.purged.is_empty() || !got.merged.dropped.is_empty() {
                tracing::info!(kind = folder.kind, "an offer held versions purged or too old, left out");
            }
            held.store.save_head(&held.head, now).map_err(internal)?;
            Ok(())
        })
        .await
    }

    /// The head of folder `kind` of `workspace` as a bundle, with the
    /// blobs of `have` left out.
    pub async fn fetch(&self, kind: &str, workspace: &str, account: impl FnOnce() -> Account, join: impl FnOnce(&Log), have: BTreeSet<Blob>) -> Result<Vec<u8>, RpcError> {
        self.with_folder(kind, workspace, account, join, move |held, a, _| {
            let is_file = |p: &str| moonlet_core::team_memory::is_wiki_page(p, &a.projects);
            bundle_head(&held.store, &held.head, &have, &is_file).map_err(internal)
        })
        .await
    }

    /// Runs `f` on the folder, loaded first when this host holds it in no
    /// memory yet, and with the account's purges applied, off the async
    /// threads: one request at a time. A head waiting for its second is
    /// written a second later.
    async fn with_folder<T: Send + 'static>(
        &self,
        kind: &str,
        workspace: &str,
        account: impl FnOnce() -> Account,
        join: impl FnOnce(&Log),
        f: impl FnOnce(&mut Held, &mut Account, u64) -> Result<T, RpcError> + Send + 'static,
    ) -> Result<T, RpcError> {
        let mut held = self.held.lock().await;
        // The clock is forked only now, and taken back before the next
        // request may fork it: two requests never stamp from one fork.
        let mut a = account();
        let key = (kind.to_string(), workspace.to_string());
        let taken = held.remove(&key);
        let (kind, workspace) = key.clone();
        let run = tokio::task::spawn_blocking(move || {
            let now = moonlet_core::account::now_ms();
            let out = (|| {
                let mut h = match taken {
                    Some(h) => h,
                    None => {
                        let store = Store::open(&a.team, &kind, &workspace, &a.workspaces).map_err(|e| RpcError::new("invalid_params", format!("{e:#}")))?;
                        let head = store.load(&mut a.clock, now, &a.purges).map_err(internal)?;
                        Held { kind: kind.clone(), workspace: workspace.clone(), store, head, purged: Purges::default() }
                    }
                };
                if h.purged != *a.purges {
                    h.store.purge(&mut h.head, &a.purges, &BTreeSet::new()).map_err(internal)?;
                    h.purged = (*a.purges).clone();
                }
                let out = f(&mut h, &mut a, now);
                Ok::<_, RpcError>((h, out))
            })();
            (out, a.clock)
        })
        .await;
        let (out, clock) = match run {
            Ok(r) => r,
            Err(e) => return Err(internal(e)),
        };
        join(&clock);
        match out {
            Ok((h, out)) => {
                held.insert(key, h);
                out
            }
            Err(e) => Err(e),
        }
    }

    /// Writes every head that waits for its second.
    pub async fn flush(&self) {
        let mut held = self.held.lock().await;
        let now = moonlet_core::account::now_ms();
        for h in held.values_mut() {
            if let Err(e) = h.store.flush(now) {
                tracing::warn!("a synced folder's head cannot be written: {e:#}");
            }
        }
    }
}

fn internal(e: impl std::fmt::Display) -> RpcError {
    RpcError::new("internal", e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use moonlet_core::synced_folder::{Manifest, Version, check};
    use moonlet_core::synced_transfer::{decode_bundle, encode_bundle};
    use moonlet_proto::types::Stamp;
    use std::collections::BTreeMap;
    use std::sync::Mutex;

    /// A page `path` made by `member` at `ms`, as a bundle.
    fn page(path: &str, text: &str, ms: u64, member: &str) -> Vec<u8> {
        use sha2::{Digest, Sha256};
        let blob = Blob(Sha256::digest(text.as_bytes()).into());
        let stamp = Stamp { ms, n: 0, member: member.into() };
        let manifest = Manifest::from([(path.to_string(), Version { stamp, blob: Some(blob), base: None })]);
        encode_bundle(&check(manifest, |_| true).unwrap(), &BTreeMap::from([(blob, text.as_bytes().to_vec())]))
    }

    /// Two Macs' offers taken at once are stamped one after the other by
    /// the account's clock, never alike: each forks the clock only once
    /// it holds the folders, and gives it back before the next does
    /// (#831 review).
    #[tokio::test]
    async fn two_offers_put_at_once_are_never_stamped_alike() {
        let team = tempfile::tempdir().unwrap();
        let now = moonlet_core::account::now_ms();
        let hour = 3_600_000;
        // The account's clock is an hour ahead of the wall, as a change
        // from a Mac whose clock is fast leaves it: each stamp it makes
        // counts on from there.
        let clock = Mutex::new(Log::new("central"));
        clock.lock().unwrap().witness(now, &Stamp { ms: now + hour, n: 5, member: "mini".into() });
        let account = || Account {
            team: team.path().to_path_buf(),
            workspaces: vec!["ws-1".into()],
            projects: vec![],
            purges: Arc::new(Purges::default()),
            clock: clock.lock().unwrap().clock_fork(),
        };
        let join = |fork: &Log| clock.lock().unwrap().clock_join(fork);
        let members = BTreeSet::from(["lap".to_string(), "mini".to_string()]);
        // Both stamped two hours ahead: each is taken as a stamp of the
        // central host's own.
        let folders = TeamFolders::default();
        let (a, b) = tokio::join!(
            folders.put("wiki", "ws-1", account, join, "lap".into(), members.clone(), page("team/a.md", "from lap", now + 2 * hour, "lap")),
            folders.put("wiki", "ws-1", account, join, "mini".into(), members.clone(), page("team/b.md", "from mini", now + 2 * hour, "mini")),
        );
        (a.unwrap(), b.unwrap());
        let head = decode_bundle(&folders.fetch("wiki", "ws-1", account, join, BTreeSet::new()).await.unwrap()).unwrap().manifest;
        let stamps: Vec<(u64, u32, &str)> = head.values().map(|v| (v.stamp.ms, v.stamp.n, v.stamp.member.as_str())).collect();
        assert_eq!(stamps, [(now + hour, 6, "central"), (now + hour, 7, "central")]);
    }
}
