//! Synced folders (X142 6c). The central host's side keeps each folder's
//! store and head while the daemon runs, takes members' offers in and
//! hands its head out; who may call, and for which folder, is the
//! daemon's to check first (`Daemon::handle_folder`). A member's side
//! runs rounds over its link: offer what changed, take the head.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::Arc;

use moonlet_core::account::Log;
use moonlet_core::synced_folder::{Blob, Head, Manifest, Purges};
use moonlet_core::synced_disk::{FolderDisk, WikiDisk};
use moonlet_core::synced_store::{Authors, FolderKind, LIVE_CAP, STORE_CAP, Store, WIKI};
use moonlet_core::team_folder::TeamDisk;
use moonlet_core::synced_transfer::{Alone, Folder, Member, Offer, OwnRound, PurgeStopped, Seen, adopt_round, bundle_head, load_mine, offer_round, own_round, purge_alone, receive, take_round};
use moonlet_proto::RpcError;

/// One folder as this host holds it: its store, its head, and the purges
/// last applied to them.
struct Held {
    night: Option<String>,
    kind: &'static FolderKind,
    workspace: String,
    store: Store,
    head: Head,
    purged: Purges,
    /// What this host's own wiki holds, as its last own round left it:
    /// read from the store's record at its first own round.
    own: Option<Manifest>,
    /// What its last own round read of each of its own pages.
    own_seen: Seen,
}

/// Where a synced folder's files are on this host, by its kind.
pub enum Spot {
    /// A workspace's wiki: the folder its teammates share, holding `wiki/`,
    /// the projects this host knows, and where its index is kept.
    Wiki { shared: PathBuf, projects: Vec<String>, index_dir: PathBuf, index_name: String },
    /// A workspace's team folder (X127): the team folder
    /// `~/.moonlet/team`, and the workspace's teammates this host lists.
    Team { root: PathBuf, ids: Vec<String> },
}

impl Spot {
    /// Runs `f` with the folder's disk for workspace `ws` at `now_ms`.
    fn with_disk<R>(&self, ws: &str, now_ms: u64, f: impl FnOnce(&dyn FolderDisk) -> R) -> R {
        match self {
            Spot::Wiki { shared, projects, index_dir, index_name } => f(&WikiDisk { shared, projects, index: Some((index_dir.as_path(), index_name.as_str())) }),
            Spot::Team { root, ids } => f(&TeamDisk::new(root, ws, ids, now_ms)),
        }
    }
}

/// Where this host's own copy of a folder of a workspace is.
pub struct OwnPlace {
    pub spot: Spot,
}

/// What the central host needs of the account for one request.
pub struct Account {
    /// The team folder, `~/.moonlet/team`.
    pub team: PathBuf,
    /// The workspace ids this host knows.
    pub workspaces: Vec<String>,
    pub purges: Arc<Purges>,
    /// A fork of the account's clock, taken back once the request is done.
    pub clock: Log,
    /// Who writes what (X127).
    pub authors: Authors,
    /// Whether this host is the central host: one just made a member still
    /// serves the Macs linked to it.
    pub central: bool,
}

#[derive(Default)]
pub struct TeamFolders {
    held: tokio::sync::Mutex<HashMap<(String, String), Held>>,
    /// Each folder's head as its last request left it, by kind and
    /// workspace, for the app's list: a list never waits for a member's put
    /// or fetch (X142 10a).
    views: std::sync::Mutex<HashMap<(String, String), Manifest>>,
    /// What each folder whose head cannot be read had purged on its own
    /// ([`TeamFolders::purge_alone`]), by kind and workspace.
    unread: tokio::sync::Mutex<HashMap<(String, String), Seen>>,
    unread_warned: OncePerPurges,
}

impl TeamFolders {
    /// The head this host holds of workspace `ws`'s folder of `kind`, for
    /// the app's list (X142 10a).
    pub fn view(&self, kind: &str, ws: &str) -> Option<Manifest> {
        self.views.lock().unwrap().get(&(kind.to_string(), ws.to_string())).cloned()
    }

    /// Reads every page of this host's own wiki again at its next round.
    pub async fn read_all_again(&self) {
        for h in self.held.lock().await.values_mut() {
            h.own_seen.clear();
        }
    }

    /// Takes `pack`, a bundle `from` offered, into folder `kind` of
    /// `workspace`; `members` are the account's logs. Refused whole, or
    /// taken. The clock it stamps with is forked by `account` and given
    /// back to `join`, both while it holds the folders.
    pub async fn put(&self, kind: &str, workspace: &str, account: impl FnOnce() -> Result<Account, RpcError>, join: impl FnOnce(&Log), from: String, members: BTreeSet<String>, pack: Vec<u8>) -> Result<(), RpcError> {
        self.with_folder(kind, workspace, account, join, move |held, a, now| {
            let folder = Folder { kind: held.kind.name, workspace: &held.workspace, is_file: &held.kind.is_file, members: &members, purges: &a.purges, live_cap: LIVE_CAP, store_cap: STORE_CAP, authors: &a.authors };
            let before = held.head.clone();
            let got = receive(&held.store, &mut held.head, &folder, &from, &pack, &mut a.clock, now).map_err(|e| match e {
                // A code of its own: the member then sends every page's text.
                moonlet_core::synced_folder::Refused::MissingBlob => RpcError::new(LOST_TEXT, "the offer names a page's text this host does not hold"),
                e => RpcError::new("invalid_params", format!("the offer was refused: {e:?}")),
            })?;
            if !got.merged.aside.is_empty() {
                tracing::info!(kind = folder.kind, set_aside = got.merged.aside.len(), "an offer met changes made at once; the lost versions are set aside");
            }
            if !got.purged.is_empty() || !got.merged.dropped.is_empty() {
                tracing::info!(kind = folder.kind, "an offer held versions purged or too old, left out");
            }
            // A delete and a seen stamp past the 30 days kept leave the head.
            moonlet_core::synced_folder::prune(&mut held.head, now);
            // On the disk before the put is answered: one the head cannot
            // be written for is refused and takes nothing, so no member
            // ever holds a version a restart would not find.
            if let Err(e) = held.store.keep_head(&held.head) {
                held.head = before;
                return Err(internal(e));
            }
            Ok(())
        })
        .await
    }

    /// The head of folder `kind` of `workspace` as a bundle, with the
    /// blobs of `have` left out.
    pub async fn fetch(&self, kind: &str, workspace: &str, account: impl FnOnce() -> Result<Account, RpcError>, join: impl FnOnce(&Log), have: BTreeSet<Blob>) -> Result<Vec<u8>, RpcError> {
        self.with_folder(kind, workspace, account, join, move |held, _, _| {
            bundle_head(&held.store, &held.head, &have, &held.kind.is_file).map_err(internal)
        })
        .await
    }

    /// This host's round of its own wiki of `workspace` (X142 6c-central):
    /// its teammates' pages in `place.shared` taken into the head it holds
    /// for every member as the offer of `me`, its own log, with `members`
    /// the account's logs; then the head written out there. One request
    /// at a time with the members' puts and fetches.
    pub async fn own_round(&self, kind: &'static FolderKind, workspace: &str, account: impl FnOnce() -> Result<Account, RpcError>, join: impl FnOnce(&Log), place: OwnPlace, members: BTreeSet<String>, me: String) -> Result<OwnRound, RpcError> {
        self.with_folder(kind.name, workspace, account, join, move |held, a, now| {
            let Held { workspace, store, head, own, own_seen, .. } = held;
            let own = own.get_or_insert_with(|| own_files(store, own_seen));
            let folder = Folder { kind: kind.name, workspace, is_file: &kind.is_file, members: &members, purges: &a.purges, live_cap: LIVE_CAP, store_cap: STORE_CAP, authors: &a.authors };
            let round = place.spot.with_disk(workspace, now, |disk| {
                let mut member = Member { store, place: disk, seen: own_seen };
                own_round(&mut member, own, head, &folder, &me, &mut a.clock, now)
            });
            let round = round.map_err(own_error)?;
            // The round kept the head it took; what the prune drops is
            // kept too, before a member fetches it.
            let taken = head.clone();
            moonlet_core::synced_folder::prune(head, now);
            if *head != taken {
                store.keep_head(head).map_err(internal)?;
            }
            Ok(round)
        })
        .await
    }

    /// Carries the purges out on this host's wiki of `workspace`, with no
    /// round (X142 12): its team files are off. A head that cannot be read
    /// stays as it is; its pages then go by this host's own record. Gives
    /// whether a page went, so the wiki index changed.
    pub async fn purge_alone(&self, kind: &'static FolderKind, workspace: &str, account: impl Fn() -> Result<Account, RpcError>, join: impl FnOnce(&Log), place: OwnPlace) -> Result<bool, RpcError> {
        let place = Arc::new(place);
        let carry_out = |store: &mut Store, own: &mut Manifest, seen: &mut Seen, workspace: &str, purges: &Purges, place: &OwnPlace| {
            let no_members = BTreeSet::new();
            let folder = Folder { kind: kind.name, workspace, is_file: &kind.is_file, members: &no_members, purges, live_cap: LIVE_CAP, store_cap: STORE_CAP, authors: &moonlet_core::synced_store::NO_AUTHORS };
            place.spot.with_disk(workspace, moonlet_core::account::now_ms(), |disk| {
                let mut member = Member { store, place: disk, seen };
                purge_alone(&mut member, Alone::Central(own), &folder).map_err(own_error)
            })
        };
        let at = place.clone();
        let out = self
            .with_folder(kind.name, workspace, &account, join, move |held, a, _| {
                let Held { workspace, store, own, own_seen, .. } = held;
                let own = own.get_or_insert_with(|| own_files(store, own_seen));
                carry_out(store, own, own_seen, workspace, &a.purges, &at)
            })
            .await;
        if !out.as_ref().is_err_and(|e| e.code == UNREAD) {
            return out;
        }
        let mut unread = self.unread.lock().await;
        let key = (kind.name.to_string(), workspace.to_string());
        let seen = unread.remove(&key);
        let (a, ws) = (account()?, workspace.to_string());
        if self.unread_warned.first(&format!("{}\0{workspace}", kind.name), &a.purges) {
            tracing::warn!(workspace = %workspace, "a purge goes by this host's own record of a wiki whose head cannot be read: its store may still hold a purged page's text");
        }
        let run = tokio::task::spawn_blocking(move || {
            let mut store = Store::open(&a.team, kind.name, &ws, &a.workspaces).map_err(internal)?;
            let mut read = Seen::new();
            let mut own = own_files(&store, &mut read);
            let mut seen = seen.unwrap_or(read);
            let out = carry_out(&mut store, &mut own, &mut seen, &ws, &a.purges, &place);
            Ok::<_, RpcError>((seen, out))
        });
        let (seen, out) = run.await.map_err(|_| internal(stopped_early()))??;
        unread.insert(key, seen);
        out
    }

    /// Runs `f` on the folder, loaded first when this host holds it in no
    /// memory yet, and with the account's purges applied, off the async
    /// threads: one request at a time. A head waiting for its second is
    /// written a second later.
    async fn with_folder<T: Send + 'static>(
        &self,
        kind: &str,
        workspace: &str,
        account: impl FnOnce() -> Result<Account, RpcError>,
        join: impl FnOnce(&Log),
        f: impl FnOnce(&mut Held, &mut Account, u64) -> Result<T, RpcError> + Send + 'static,
    ) -> Result<T, RpcError> {
        let mut held = self.held.lock().await;
        // The clock is forked only now, and taken back before the next
        // request may fork it: two requests never stamp from one fork.
        let mut a = account()?;
        let key = (kind.to_string(), workspace.to_string());
        let taken = held.remove(&key);
        let (kind, workspace) = key.clone();
        // The folder goes back whatever happens to the request: a head an
        // earlier put took may still wait for its second in it.
        let run = tokio::task::spawn_blocking(move || {
            let now = moonlet_core::account::now_ms();
            // Held from before this host was a member for a while: its files
            // are later (X142). Not while it is one.
            let mut h = match taken.filter(|h| !a.central || h.store.member_record().is_none()) {
                Some(h) => h,
                None => {
                    let loaded = Store::open(&a.team, &kind, &workspace, &a.workspaces)
                        // Fixed words: the error may name this host's paths.
                        .map_err(|_| RpcError::new("invalid_params", "this synced folder cannot be opened"))
                        .and_then(|mut store| {
                            if a.central {
                                store.start_as_central().map_err(internal)?;
                            }
                            let unread = |e: anyhow::Error| match moonlet_core::synced_store::needs_resync(&e) {
                                true => RpcError::new(UNREAD, format!("{e:#}")),
                                false => internal(e),
                            };
                            store.load(&mut a.clock, now, &a.purges).map(|head| (store, head)).map_err(unread)
                        });
                    match loaded {
                        Ok((store, head)) => Held { night: None, kind: store.kind(), workspace: workspace.clone(), store, head, purged: Purges::default(), own: None, own_seen: Seen::new() },
                        Err(e) => return (None, Err(e), a.clock),
                    }
                }
            };
            if h.purged != *a.purges {
                if let Err(e) = h.store.purge(&mut h.head, &a.purges, &BTreeSet::new()) {
                    return (Some(h), Err(internal(e)), a.clock);
                }
                h.purged = (*a.purges).clone();
            }
            let out = f(&mut h, &mut a, now);
            (Some(h), out, a.clock)
        })
        .await;
        match run {
            Ok((h, out, clock)) => {
                join(&clock);
                if let Some(h) = h {
                    self.views.lock().unwrap().insert((h.kind.name.to_string(), h.workspace.clone()), h.head.files.clone());
                    held.insert(key, h);
                }
                out
            }
            // Only a panic: the folder is loaded again from its files. Its
            // words never go out: they may name a page.
            Err(_) => Err(RpcError::new("internal", "the synced folder's request stopped early")),
        }
    }

    /// Keeps each head held as night `day`'s copy, once a day, then sweeps
    /// what no copy names. Run on the team's tick.
    pub async fn night(&self, day: &str) {
        let mut held = self.held.lock().await;
        for h in held.values_mut() {
            nightly(&h.store, &h.head, &mut h.night, day);
        }
    }
}

/// Writes `head` as night `day`'s copy and sweeps, unless `last` says
/// that was done today.
fn nightly(store: &Store, head: &Head, last: &mut Option<String>, day: &str) {
    if last.as_deref() == Some(day) {
        return;
    }
    match store.save_night(head, day).and_then(|()| store.sweep(head, &BTreeSet::new())) {
        Ok(_) => *last = Some(day.to_string()),
        Err(e) => tracing::warn!("a synced folder's night cannot be kept: {e:#}"),
    }
}

/// This host's own copy of each workspace's wiki, as a member (X142 6c).
#[derive(Default)]
pub struct MemberFolders {
    /// By kind and workspace.
    held: tokio::sync::Mutex<HashMap<(String, String), Mine>>,
    /// What the app is shown of each, kept apart so a list never waits
    /// for a round (X142 10a).
    views: std::sync::Mutex<HashMap<(String, String), View>>,
}

/// What the app is shown of a member's wiki (X142 10a): the manifest its
/// last round that wrote left, and whether its last round did.
#[derive(Debug, Clone, Default)]
pub struct View {
    pub files: Manifest,
    /// When a round last left it in step, in ms.
    pub in_step_at: Option<u64>,
    /// Its last round did, and its link has not come back since.
    pub in_step: bool,
}

/// A member's folder: its store, and its manifest after the last round.
struct Mine {
    store: Store,
    mine: Manifest,
    night: Option<String>,
    /// What its last round read of each page, so an unchanged page is not
    /// read again.
    seen: Seen,
    /// Its head and nights could not be read: its next round takes the
    /// central host's head as its tree and offers nothing.
    adopt: bool,
    /// The central host refused its last offer as missing a blob (it lost
    /// what it took): the next offer carries every page's blob.
    every_blob: bool,
}

impl Mine {
    /// Workspace `ws`'s folder of `kind` as its files have it.
    fn load(kind: &FolderKind, ws: &str, p: &mut Place, now: u64) -> anyhow::Result<Mine> {
        let store = Store::open(&p.team, kind.name, ws, &p.workspaces)?;
        match load_mine(&store, &mut p.clock, now) {
            Ok((mine, seen)) => Ok(Mine { store, mine, night: None, seen, adopt: false, every_blob: false }),
            // Only a head and nights that are lost: any other error is
            // tried again at the next tick.
            Err(e) if !moonlet_core::synced_store::needs_resync(&e) => Err(e),
            Err(e) => {
                tracing::warn!("a synced folder takes its central host's tree: {e:#}");
                Ok(Mine { store, mine: Manifest::new(), night: None, seen: Seen::new(), adopt: true, every_blob: false })
            }
        }
    }
}

/// Where a member's folder of one workspace lives on this host.
pub struct Place {
    pub team: PathBuf,
    pub workspaces: Vec<String>,
    /// Where its files are.
    pub spot: Spot,
    /// Who writes what (X127).
    pub authors: Authors,
    pub purges: Arc<Purges>,
    /// A fork of the account's clock, taken back once the round is done.
    pub clock: Log,
    /// Where pages a lost head's round takes out of the wiki are kept,
    /// `<home>/sync-leftovers`.
    pub leftovers: PathBuf,
}

/// What a member's round did.
#[derive(Debug, Default)]
pub struct Round {
    /// Pages the round could not write (a count, never a path).
    pub skipped: usize,
    /// Whether purges it missed were applied, so the wiki index changed.
    pub purged: bool,
}

impl MemberFolders {
    /// What the app is shown of workspace `ws`'s folder of `kind`.
    pub fn view(&self, kind: &str, ws: &str) -> Option<View> {
        self.views.lock().unwrap().get(&(kind.to_string(), ws.to_string())).cloned()
    }

    /// The link to the central host came back: each wiki catches up.
    pub fn link_back(&self) {
        for v in self.views.lock().unwrap().values_mut() {
            v.in_step = false;
        }
    }

    /// Notes how a round of folder `key` ended: in step with `files`, or
    /// not.
    fn note(&self, key: &(String, String), files: Option<&Manifest>) {
        let mut views = self.views.lock().unwrap();
        let v = views.entry(key.clone()).or_default();
        v.in_step = files.is_some();
        if let Some(f) = files {
            v.files = f.clone();
            v.in_step_at = Some(moonlet_core::account::now_ms());
        }
    }

    /// One round of workspace `ws`'s wiki with the central host over
    /// `host`: the purges missed applied, what changed offered, the head
    /// fetched and written out; or, for a folder whose head could not be
    /// read, only the head fetched and taken as its tree. One round at a
    /// time; the folder is kept whatever happens. Gives back the clock.
    pub async fn round(&self, kind: &'static FolderKind, ws: &str, p: Place, host: Arc<moonlet_link::Host>) -> (anyhow::Result<Round>, Log) {
        let mut held = self.held.lock().await;
        let key = (kind.name.to_string(), ws.to_string());
        let taken = held.remove(&key);
        let ws_owned = ws.to_string();
        // First half, off the async threads.
        let first = tokio::task::spawn_blocking(move || {
            let mut p = p;
            let now = moonlet_core::account::now_ms();
            let mut m = match taken.map_or_else(|| Mine::load(kind, &ws_owned, &mut p, now), Ok) {
                Ok(m) => m,
                Err(e) => return (None, Err(e), p),
            };
            if m.adopt {
                return (Some(m), Ok(None), p);
            }
            let offer = {
                let Place { spot, authors, purges, clock, .. } = &mut p;
                let no_members = BTreeSet::new();
                // The caps and members are the central host's to hold an offer to.
                let folder = Folder { kind: kind.name, workspace: &ws_owned, is_file: &kind.is_file, members: &no_members, purges, live_cap: LIVE_CAP, store_cap: STORE_CAP, authors };
                spot.with_disk(&ws_owned, now, |disk| {
                    let mut member = Member { store: &mut m.store, place: disk, seen: &mut m.seen };
                    offer_round(&mut member, &mut m.mine, &folder, clock, now, m.every_blob)
                })
            };
            (Some(m), offer.map(Some), p)
        })
        .await;
        let (m, offer, mut p) = match first {
            Ok(r) => r,
            Err(_) => return (Err(stopped_early()), Log::new("")),
        };
        let Some(mut m) = m else {
            self.note(&key, None);
            return (offer.map(|_| Round::default()), p.clock);
        };
        let offer = match offer {
            Ok(o) => o,
            Err(e) => {
                held.insert(key.clone(), m);
                self.note(&key, None);
                return (Err(e), p.clock);
            }
        };
        let fetched = match &offer {
            Some(o) => exchange(kind, ws, o, &host).await,
            None => fetch(kind, ws, BTreeSet::new(), &host).await,
        };
        let fetched = match fetched {
            Ok(f) => f,
            Err(e) => {
                // Kept until a round goes through: a link lost on the way
                // to the next offer leaves it set.
                m.every_blob |= e.is::<LostText>();
                held.insert(key.clone(), m);
                self.note(&key, None);
                return (Err(e), p.clock);
            }
        };
        // Second half.
        let ws_owned = ws.to_string();
        let second = tokio::task::spawn_blocking(move || {
            let now = moonlet_core::account::now_ms();
            let out = {
                let Place { spot, authors, purges, clock, leftovers, .. } = &mut p;
                let no_members = BTreeSet::new();
                let synced = Folder { kind: kind.name, workspace: &ws_owned, is_file: &kind.is_file, members: &no_members, purges, live_cap: LIVE_CAP, store_cap: STORE_CAP, authors };
                spot.with_disk(&ws_owned, now, |disk| {
                    let mut member = Member { store: &mut m.store, place: disk, seen: &mut m.seen };
                    match &offer {
                        Some(o) => take_round(&mut member, o, &fetched, &synced, clock, now).map(|(mine, skipped)| (mine, skipped, !o.purged.is_empty())),
                        None => {
                            let folder = || crate::sync::make_leftovers_folder(leftovers, &format!("{}-{ws_owned}", kind.name));
                            adopt_round(&mut member, &fetched, &synced, clock, now, &folder)
                        }
                    }
                })
            };
            let round = out.map(|(mine, skipped, purged)| {
                m.mine = mine;
                m.adopt = false;
                m.every_blob = false;
                Round { skipped, purged }
            });
            (m, round, p.clock)
        })
        .await;
        match second {
            Ok((m, round, clock)) => {
                self.note(&key, round.is_ok().then_some(&m.mine));
                held.insert(key, m);
                (round, clock)
            }
            // Only a panic: the folder is loaded again from its files.
            Err(_) => {
                self.note(&key, None);
                (Err(stopped_early()), Log::new(""))
            }
        }
    }

    /// Carries the purges out on workspace `ws`'s wiki here, with no round
    /// (X142 12): its team files are off. Gives whether a page went, so
    /// the wiki index changed, and the clock back.
    pub async fn purge_alone(&self, kind: &'static FolderKind, ws: &str, p: Place) -> (anyhow::Result<bool>, Log) {
        let mut held = self.held.lock().await;
        let key = (kind.name.to_string(), ws.to_string());
        let taken = held.remove(&key);
        let ws_owned = ws.to_string();
        let run = tokio::task::spawn_blocking(move || {
            let mut p = p;
            let mut m = match taken.map_or_else(|| Mine::load(kind, &ws_owned, &mut p, moonlet_core::account::now_ms()), Ok) {
                Ok(m) => m,
                Err(e) => return (None, Err(e), p.clock),
            };
            let no_members = BTreeSet::new();
            let folder = Folder { kind: kind.name, workspace: &ws_owned, is_file: &kind.is_file, members: &no_members, purges: &p.purges, live_cap: LIVE_CAP, store_cap: STORE_CAP, authors: &p.authors };
            let out = p.spot.with_disk(&ws_owned, moonlet_core::account::now_ms(), |disk| {
                let mut member = Member { store: &mut m.store, place: disk, seen: &mut m.seen };
                let of = if m.adopt { Alone::Unread } else { Alone::Member(&mut m.mine) };
                purge_alone(&mut member, of, &folder)
            });
            (Some(m), out, p.clock)
        })
        .await;
        let Ok((m, out, clock)) = run else { return (Err(stopped_early()), Log::new("")) };
        if let Some(m) = m {
            // What the app lists once they are on again names no page gone.
            if let Some(v) = self.views.lock().unwrap().get_mut(&key) {
                v.files = m.mine.clone();
            }
            held.insert(key, m);
        }
        (out, clock)
    }

    /// Reads every page again at the next round, its size and times aside.
    pub async fn read_all_again(&self) {
        for m in self.held.lock().await.values_mut() {
            m.seen.clear();
        }
    }

    /// Writes every head that waits for its second, and once a day, after
    /// the night hour (`night`), keeps each as that night's copy, then sweeps. Run on the team's tick,
    /// never during a round: both wait for the same lock. Once this host is
    /// the central host (`member` is false) none is held: its own rounds
    /// change the wiki, and it loads its latest record when it is a member
    /// again (X142).
    pub async fn tick(&self, night: Option<&str>, member: bool) {
        let mut held = self.held.lock().await;
        let now = moonlet_core::account::now_ms();
        for m in held.values_mut() {
            if let Err(e) = m.store.flush(now) {
                tracing::warn!("a synced folder's head cannot be written: {e:#}");
            }
            // One waiting to take the central host's tree has none of its
            // own to keep yet.
            if let Some(day) = night.filter(|_| !m.adopt) {
                let head = m.seen.record(&m.mine);
                nightly(&m.store, &head, &mut m.night, day);
            }
        }
        held.retain(|_, _| member);
    }
}

/// How many folder requests a member may make a minute (X142 10c): a
/// day's copy is bundled whole at each `folder.day`, so few of those; a
/// `folder.put` is not counted.
pub const FOLDER_DAYS_A_MINUTE: u32 = 30;
pub const FOLDER_REQUESTS_A_MINUTE: u32 = 600;

/// Each member's folder requests in the current minute, by its log name.
#[derive(Default)]
pub struct FolderRate {
    counts: std::sync::Mutex<HashMap<(String, bool), (u64, u32)>>,
}

impl FolderRate {
    /// Whether `member` may make a `method` request now; counted when it
    /// may. A `folder.put` always may: it takes the pack its offer already
    /// sent, which would otherwise be left waiting.
    pub fn allow(&self, member: &str, method: &str, now_ms: u64) -> bool {
        if method == moonlet_proto::methods::FOLDER_PUT {
            return true;
        }
        let day = method == moonlet_proto::methods::FOLDER_DAY;
        let minute = now_ms / 60_000;
        let most = if day { FOLDER_DAYS_A_MINUTE } else { FOLDER_REQUESTS_A_MINUTE };
        let mut counts = self.counts.lock().unwrap();
        // Only this minute's counts are kept.
        counts.retain(|_, (at, _)| *at == minute);
        let (_, n) = counts.entry((member.to_string(), day)).or_insert((minute, 0));
        if *n >= most {
            return false;
        }
        *n += 1;
        true
    }
}

/// The digest of each day's copy of a workspace's wiki this host has read
/// (X142 9a): a day's copy is not read again until the wiki's re-read
/// clears them, so a copy edited by hand is found then. A digest a day was
/// refused at is kept too, so the same copy is not fetched again.
#[derive(Default)]
pub struct DayDigests {
    read: std::sync::Mutex<HashMap<(String, String), Option<String>>>,
    /// By workspace and day, the copies on a member that some pages were
    /// left out of (X142 10d).
    partial: std::sync::Mutex<HashMap<String, BTreeMap<String, DayRecord>>>,
    refused: std::sync::Mutex<HashMap<(String, String), String>>,
    /// The purges the digests read were filtered by.
    by: std::sync::Mutex<Option<Purges>>,
    /// The purges last applied to each workspace's days on disk.
    applied: std::sync::Mutex<HashMap<String, Purges>>,
    /// The purges a warning was logged for, once each, that did not reach
    /// every day's copy.
    warned: OncePerPurges,
}

/// By workspace, the purges something was last logged for: logged once for
/// each change of the purges, not at every round.
#[derive(Default)]
pub struct OncePerPurges(std::sync::Mutex<HashMap<String, Purges>>);

impl OncePerPurges {
    /// Whether this is the first time for `ws` with these purges.
    pub fn first(&self, ws: &str, purges: &Purges) -> bool {
        self.0.lock().unwrap().insert(ws.to_string(), purges.clone()).as_ref() != Some(purges)
    }
}

/// The code of the error of a central host's own round that a purge
/// stopped ([`PurgeStopped`]): it goes to no client.
pub const PURGE_STOPPED: &str = "purge_stopped";

/// The code of the error of a folder whose head and nights cannot be read.
const UNREAD: &str = "unread";

/// The error of what a central host did with its own wiki.
fn own_error(e: anyhow::Error) -> RpcError {
    let code = if e.is::<PurgeStopped>() { PURGE_STOPPED } else { "internal" };
    RpcError::new(code, format!("{e:#}"))
}

/// What this host's own wiki holds by the record in `store`, the rest of
/// the record in `seen`.
fn own_files(store: &Store, seen: &mut Seen) -> Manifest {
    let kept = store.load_own();
    let files = kept.files.clone();
    *seen = Seen::starting(kept);
    files
}

/// What a member's copy of a day is of when pages were left out of it
/// (X142 10d): the digest the central host listed for the day, over every
/// page; the digest of the pages kept; and the projects whose pages were
/// left out, as this host did not know them. Kept with the daemon's own
/// files, never beside the pages: whoever can edit a page there could edit
/// this too, and the edit would stay.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct DayRecord {
    listed: String,
    kept: String,
    left_out: std::collections::BTreeSet<String>,
}

/// The records in file `records`; none where it is missing or unreadable,
/// so those days are fetched again.
fn read_records(records: &std::path::Path) -> BTreeMap<String, DayRecord> {
    std::fs::read(records).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

/// Removes the daemon's own files in `dir`, each `<workspace>.json`, of
/// workspaces not in `live` (X142 11).
pub fn keep_records(dir: &std::path::Path, live: &[String]) {
    for file in std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()) {
        let of = file.file_name().and_then(|n| n.to_str()).and_then(|n| n.strip_suffix(".json"));
        if of.is_some_and(|ws| !live.iter().any(|l| l == ws))
            && let Err(e) = std::fs::remove_file(&file)
        {
            tracing::warn!("a removed workspace's own file of its wiki stays: {e}");
        }
    }
}

impl DayDigests {
    /// Lets go of the records kept in `dir` of workspaces not in `live`,
    /// on disk and in memory: removed here or on another host, the daemon
    /// off meanwhile or not (X142 11).
    pub fn keep_workspaces(&self, dir: &std::path::Path, live: &[String]) {
        self.partial.lock().unwrap().retain(|ws, _| live.contains(ws));
        keep_records(dir, live);
    }

    pub fn clear(&self) {
        self.read.lock().unwrap().clear();
        self.refused.lock().unwrap().clear();
    }

    /// Whether a member's copy of day `day` is the central host's whose
    /// digest is `listed`: its pages have that digest or, where some were
    /// left out, it was made from that one, its pages are as they were
    /// kept, and no project left out is known now (X142 10d). `records` is
    /// the file [`DayRecord`]s of this workspace are kept in.
    fn up_to_date(&self, ws: &str, records: &std::path::Path, shared: &std::path::Path, projects: &[String], day: &str, listed: &str) -> bool {
        let on_disk = self.of(ws, shared, projects, day, None);
        if on_disk.as_deref() == Some(listed) {
            return true;
        }
        let mut all = self.partial.lock().unwrap();
        let of = all.entry(ws.to_string()).or_insert_with(|| read_records(records)).get(day);
        of.is_some_and(|of| of.listed == listed && on_disk.as_deref() == Some(&of.kept) && !projects.iter().any(|p| of.left_out.contains(p)))
    }

    /// The digest of day `day`'s copy in `shared`, none when there is no
    /// copy, read once.
    /// The central host gives its `purges`, so a day's digest is of its
    /// pages no purge reaches; a member gives none, so a copy that still
    /// holds a purged page reads as another.
    pub fn of(&self, ws: &str, shared: &std::path::Path, projects: &[String], day: &str, purges: Option<&Purges>) -> Option<String> {
        if let Some(p) = purges {
            let mut by = self.by.lock().unwrap();
            if by.as_ref() != Some(p) {
                self.read.lock().unwrap().clear();
                *by = Some(p.clone());
            }
        }
        let key = (ws.to_string(), day.to_string());
        if let Some(d) = self.read.lock().unwrap().get(&key) {
            return d.clone();
        }
        let d = moonlet_core::team_memory::day_pages(shared, day, projects).ok().map(|p| {
            let p = match purges {
                Some(purges) => unpurged(p, shared, ws, day, purges),
                None => p,
            };
            moonlet_core::team_memory::day_digest(&p)
        });
        self.read.lock().unwrap().insert(key, d.clone());
        d
    }

    /// Notes the copy of day `day` just written, and keeps what it is of
    /// when pages were left out of it.
    fn set(&self, ws: &str, records: &std::path::Path, day: &str, of: DayRecord) -> std::io::Result<()> {
        self.read.lock().unwrap().insert((ws.to_string(), day.to_string()), Some(of.kept.clone()));
        let mut all = self.partial.lock().unwrap();
        let days = all.entry(ws.to_string()).or_insert_with(|| read_records(records));
        let had = days.remove(day);
        if of.left_out.is_empty() && had.is_none() {
            return Ok(());
        }
        if !of.left_out.is_empty() {
            days.insert(day.to_string(), of);
        }
        while days.len() > moonlet_core::team_memory::NIGHTS_KEPT {
            days.pop_first();
        }
        if let Some(dir) = records.parent() {
            moonlet_core::paths::ensure_private_dir(dir)?;
        }
        moonlet_core::paths::write_whole(records, &serde_json::to_vec(days)?, 0o600)
    }

    /// Removes from workspace `ws`'s days on disk in `shared` every page
    /// `purges` reaches, once for each change of the purges (X142 9a,
    /// Kevin a596): a purge reaches the days copied before it.
    pub fn apply_purges(&self, ws: &str, shared: &std::path::Path, purges: &Purges) {
        if purges.is_empty() || self.applied.lock().unwrap().get(ws) == Some(purges) {
            return;
        }
        // Not done (another copy held the lock, or a page stayed): tried
        // again at the next round.
        // Each day's write time read once, before anything of the day is
        // removed: a removal moves its folder's change time.
        let written = std::cell::RefCell::new(HashMap::new());
        let out = moonlet_core::team_memory::purge_days(shared, |day, path| {
            let at = *written.borrow_mut().entry(day.to_string()).or_insert_with(|| moonlet_core::team_memory::day_written_ms(shared, day));
            purges.reaches_day(WIKI.name, ws, path, day, at)
        });
        let (Ok(removed) | Err(removed)) = out;
        if removed > 0 {
            tracing::info!(removed, "purged pages left the wiki's days");
            self.clear();
        }
        if out.is_ok() {
            self.applied.lock().unwrap().insert(ws.to_string(), purges.clone());
        } else if self.warned.first(ws, purges) {
            tracing::warn!("purged pages did not yet leave every day's copy of the wiki; tried again at each round");
        }
    }
}

/// `pages` of day `day` of workspace `ws`'s wiki, without those a purge
/// reaches.
fn unpurged(pages: std::collections::BTreeMap<String, String>, shared: &std::path::Path, ws: &str, day: &str, purges: &Purges) -> std::collections::BTreeMap<String, String> {
    let written = moonlet_core::team_memory::day_written_ms(shared, day);
    pages.into_iter().filter(|(path, _)| !purges.reaches_day(WIKI.name, ws, path, day, written)).collect()
}

/// Day `day`'s copy of the wiki in `shared` as a bundle, for a member
/// (X142 9a): each page a blob, stamped by no one.
pub fn day_bundle(shared: &std::path::Path, projects: &[String], day: &str, ws: &str, purges: &Purges) -> anyhow::Result<Vec<u8>> {
    use moonlet_core::synced_folder::{Version, check};
    use moonlet_proto::types::Stamp;
    use sha2::{Digest, Sha256};
    let pages = unpurged(moonlet_core::team_memory::day_pages(shared, day, projects)?, shared, ws, day, purges);
    let (mut manifest, mut blobs) = (Manifest::new(), std::collections::BTreeMap::new());
    for (path, text) in pages {
        let blob = Blob(Sha256::digest(text.as_bytes()).into());
        manifest.insert(path, Version { stamp: Stamp { ms: 0, n: 0, member: "central".into() }, blob: Some(blob), base: None, of: None });
        blobs.insert(blob, text.into_bytes());
    }
    let checked = check(manifest, |_| true).map_err(|e| anyhow::anyhow!("the day's copy cannot be sent: {e:?}"))?;
    Ok(moonlet_core::synced_transfer::encode_bundle(&checked, &blobs))
}

/// The most days a member fetches in one round.
const DAYS_A_ROUND: usize = 5;

/// Makes this host's copies of workspace `ws`'s wiki in `shared` the
/// central host's (X142 9a): each day the central host keeps whose copy
/// here is missing or another is fetched and written whole, a few a
/// round, and a day it keeps no copy of goes. With no day there yet,
/// none goes. Returns how many days were written.
pub async fn follow_days(ws: &str, records: PathBuf, shared: PathBuf, projects: Vec<String>, purges: Arc<Purges>, host: &moonlet_link::Host, digests: &Arc<DayDigests>) -> anyhow::Result<usize> {
    use moonlet_core::team_memory::{NIGHTS_KEPT, is_day};
    use moonlet_proto::methods as m;
    let folder = m::FolderRef { kind: WIKI.name.into(), workspace: ws.into() };
    let reply = host.request(m::FOLDER_DAYS, serde_json::to_value(&folder)?).await.map_err(rpc)?;
    let listed: m::FolderDays = serde_json::from_value(reply)?;
    // No digest: a day the central host keeps but could not read, whose
    // copy here stays as it is.
    let hex = |d: &str| d.is_empty() || (d.len() == 64 && d.bytes().all(|b| b.is_ascii_hexdigit()));
    if listed.days.len() > NIGHTS_KEPT || !listed.days.iter().all(|d| is_day(&d.day) && hex(&d.digest)) {
        anyhow::bail!("the central host's days are not a list of days");
    }
    let wanted = {
        let (digests, records, shared, projects, ws, days) = (digests.clone(), records.clone(), shared.clone(), projects.clone(), ws.to_string(), listed.days.clone());
        tokio::task::spawn_blocking(move || {
            days.into_iter()
                .filter(|d| !d.digest.is_empty())
                .filter(|d| !digests.up_to_date(&ws, &records, &shared, &projects, &d.day, &d.digest))
                .filter(|d| digests.refused.lock().unwrap().get(&(ws.clone(), d.day.clone())) != Some(&d.digest))
                .collect::<Vec<_>>()
        })
        .await?
    };
    let (mut written, mut failed) = (0, 0);
    for d in wanted.into_iter().take(DAYS_A_ROUND) {
        // One day that fails leaves the others, and the days dropped, as they go.
        match fetch_day(ws, &folder, d, &records, &shared, &projects, &purges, host, digests).await {
            Ok(()) => written += 1,
            Err(e) => {
                failed += 1;
                tracing::info!("a day of the wiki did not catch up: {e:#}");
            }
        }
    }
    if !listed.days.is_empty() {
        let keep: Vec<String> = listed.days.into_iter().map(|d| d.day).collect();
        tokio::task::spawn_blocking(move || moonlet_core::team_memory::keep_days(&shared, &keep)).await?;
    }
    if failed > 0 {
        anyhow::bail!("{failed} of the central host's days did not catch up");
    }
    Ok(written)
}

/// Fetches the central host's copy of day `d` and writes it here.
#[allow(clippy::too_many_arguments)]
async fn fetch_day(ws: &str, folder: &moonlet_proto::methods::FolderRef, d: moonlet_proto::methods::FolderDay, records: &std::path::Path, shared: &std::path::Path, projects: &[String], purges: &Arc<Purges>, host: &moonlet_link::Host, digests: &Arc<DayDigests>) -> anyhow::Result<()> {
    use moonlet_proto::methods as m;
    {
        let cap = moonlet_core::synced_transfer::FOLDER_BUNDLE_CAP as usize;
        let transfer = host.expect_pack(cap).ok_or_else(|| anyhow::anyhow!("too many packs wait on the link"))?;
        let reply = host.request(m::FOLDER_DAY, serde_json::to_value(m::FolderDayFetch { folder: folder.clone(), day: d.day.clone(), transfer })?).await.map_err(rpc)?;
        let fetched: m::FolderFetched = serde_json::from_value(reply)?;
        if fetched.pack != transfer {
            anyhow::bail!("the central host sent a day under another transfer");
        }
        let pack = host.take_expected_pack(transfer).ok_or_else(|| anyhow::anyhow!("the central host's day did not arrive"))?;
        let (records, shared, projects, digests, ws, purges) = (records.to_path_buf(), shared.to_path_buf(), projects.to_vec(), digests.clone(), ws.to_string(), purges.clone());
        let put = tokio::task::spawn_blocking(move || -> anyhow::Result<()> {
            let pages = day_of(&pack).filter(|p| p.keys().all(|path| !purges.reaches_day(WIKI.name, &ws, path, &d.day, None)));
            match pages {
                Some(pages) if moonlet_core::team_memory::day_digest(&pages) == d.digest => {
                    // Only a day checked whole loses pages here.
                    let (pages, of) = kept_here(pages, d.digest, &projects);
                    moonlet_core::team_memory::put_day(&shared, &d.day, &pages)?;
                    digests.set(&ws, &records, &d.day, of)?;
                    Ok(())
                }
                _ => {
                    digests.refused.lock().unwrap().insert((ws, d.day.clone()), d.digest);
                    anyhow::bail!("the central host's copy of a day is not one this host takes")
                }
            }
        })
        .await?;
        put
    }
}

/// The pages of a day's bundle, checked whole: each has a wiki page's
/// shape, whatever its project, and is never a copy set aside; its blob is
/// there, is what its id says and is UTF-8 text.
fn day_of(pack: &[u8]) -> Option<std::collections::BTreeMap<String, String>> {
    use moonlet_core::synced_folder::{check, check_bundle};
    let bundle = moonlet_core::synced_transfer::decode_bundle(pack).ok()?;
    let checked = check(bundle.manifest, moonlet_core::team_memory::is_wiki_path).ok()?;
    check_bundle(&checked, &bundle.blobs).ok()?;
    checked.files().iter().map(|(path, v)| Some((path.clone(), String::from_utf8(bundle.blobs.get(&v.blob?)?.clone()).ok()?))).collect()
}

/// Of a day's `pages`, listed as `listed`, those this host keeps: none of
/// a project it does not know (X142 10d); and what its copy is of.
fn kept_here(pages: std::collections::BTreeMap<String, String>, listed: String, projects: &[String]) -> (std::collections::BTreeMap<String, String>, DayRecord) {
    let (kept, rest): (std::collections::BTreeMap<_, _>, std::collections::BTreeMap<_, _>) = pages.into_iter().partition(|(path, _)| moonlet_core::team_memory::is_wiki_page(path, projects));
    let left_out = rest.keys().filter_map(|path| moonlet_core::team_memory::project_of(path)).map(str::to_string).collect();
    let of = DayRecord { listed, kept: moonlet_core::team_memory::day_digest(&kept), left_out };
    (kept, of)
}

/// The round's talk with the central host: the offer declared, its pack
/// sent and put, then the head fetched with what this host holds left out.
async fn exchange(kind: &FolderKind, ws: &str, offer: &Offer, host: &moonlet_link::Host) -> anyhow::Result<Vec<u8>> {
    use moonlet_proto::methods as m;
    let folder = m::FolderRef { kind: kind.name.into(), workspace: ws.into() };
    let transfer = host.reserve_transfer();
    let size = offer.bundle.len() as u64;
    host.request(m::FOLDER_OFFER, serde_json::to_value(m::FolderOffer { folder: folder.clone(), size, transfer })?).await.map_err(rpc)?;
    host.send_pack_as(transfer, &offer.bundle).map_err(rpc)?;
    host.request(m::FOLDER_PUT, serde_json::to_value(m::FolderPut { folder, transfer })?)
        .await
        .map_err(|e| if e.code == LOST_TEXT { anyhow::Error::new(LostText) } else { rpc(e) })?;
    fetch(kind, ws, offer.have.clone(), host).await
}

/// The central host's head of workspace `ws`'s folder of `kind`, with the
/// blobs of `have` left out.
async fn fetch(kind: &FolderKind, ws: &str, have: BTreeSet<Blob>, host: &moonlet_link::Host) -> anyhow::Result<Vec<u8>> {
    use moonlet_proto::methods as m;
    let folder = m::FolderRef { kind: kind.name.into(), workspace: ws.into() };
    let have = have.iter().map(|b| moonlet_core::hash::hex(&b.0)).collect();
    // Named here and held to the cap from its first byte.
    let cap = moonlet_core::synced_transfer::FOLDER_BUNDLE_CAP as usize;
    let transfer = host.expect_pack(cap).ok_or_else(|| anyhow::anyhow!("too many packs wait on the link"))?;
    let reply = host.request(m::FOLDER_FETCH, serde_json::to_value(m::FolderFetch { folder, have, transfer })?).await.map_err(rpc)?;
    let fetched: m::FolderFetched = serde_json::from_value(reply)?;
    if fetched.pack != transfer {
        anyhow::bail!("the central host sent its head under another transfer");
    }
    host.take_expected_pack(transfer).ok_or_else(|| anyhow::anyhow!("the central host's head did not arrive"))
}

/// The error code of an offer refused as naming a page's text the central
/// host does not hold: it lost what it took.
const LOST_TEXT: &str = "missing_blob";

/// A round's put refused with [`LOST_TEXT`].
#[derive(Debug)]
struct LostText;

impl std::fmt::Display for LostText {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the central host does not hold a page's text this host offered as kept")
    }
}

impl std::error::Error for LostText {}

fn rpc(e: RpcError) -> anyhow::Error {
    anyhow::anyhow!("{}: {}", e.code, e.message)
}

/// A round's task that panicked, without the panic's words: they may name
/// a page.
fn stopped_early() -> anyhow::Error {
    anyhow::anyhow!("the wiki round stopped early")
}

fn internal(e: impl std::fmt::Display) -> RpcError {
    RpcError::new("internal", e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use moonlet_core::synced_folder::{Manifest, Version, check};
    use moonlet_core::synced_transfer::{decode_bundle, encode_bundle};
    use moonlet_proto::methods as m;
    use moonlet_proto::types::Stamp;
    use std::collections::BTreeMap;
    use std::sync::Mutex;

    /// X142 10c: a member makes at most 30 `folder.day` and 600 other
    /// folder requests a minute; the next minute it may again, and another
    /// member is counted apart.
    #[test]
    fn a_member_is_held_to_its_folder_requests_a_minute() {
        let rate = FolderRate::default();
        let t0 = 1_800_000_000_000;
        assert!((0..30).all(|i| rate.allow("lap", m::FOLDER_DAY, t0 + i)));
        assert!(!rate.allow("lap", m::FOLDER_DAY, t0 + 30));
        assert!(rate.allow("air", m::FOLDER_DAY, t0 + 31));
        assert!((0..600).all(|i| rate.allow("lap", m::FOLDER_OFFER, t0 + i)));
        assert!(!rate.allow("lap", m::FOLDER_OFFER, t0 + 700));
        assert!(rate.allow("lap", m::FOLDER_DAY, t0 + 60_000));
        assert!(rate.allow("lap", m::FOLDER_OFFER, t0 + 60_000));
    }

    /// X142 10c: a `folder.put` is never held back, past the limit too:
    /// its pack was sent with the `folder.offer` before it, which would
    /// be left waiting with no put to take it.
    #[test]
    fn a_members_put_is_taken_past_its_limit() {
        let rate = FolderRate::default();
        let t0 = 1_800_000_000_000;
        assert!((0..600).all(|i| rate.allow("lap", m::FOLDER_OFFER, t0 + i)));
        assert!(!rate.allow("lap", m::FOLDER_OFFER, t0 + 600));
        assert!(rate.allow("lap", m::FOLDER_PUT, t0 + 601));
    }

    /// A page `path` made by `member` at `ms`, as a bundle.
    fn page(path: &str, text: &str, ms: u64, member: &str) -> Vec<u8> {
        use sha2::{Digest, Sha256};
        let blob = Blob(Sha256::digest(text.as_bytes()).into());
        let stamp = Stamp { ms, n: 0, member: member.into() };
        let manifest = Manifest::from([(path.to_string(), Version { stamp, blob: Some(blob), base: None, of: None })]);
        encode_bundle(&check(manifest, |_| true).unwrap(), &BTreeMap::from([(blob, text.as_bytes().to_vec())]))
    }

    /// X142 9a: a member takes a day's copy only when every file in it is
    /// a page of the wiki: a copy set aside, or a name no page has, refuses
    /// the whole day.
    #[test]
    fn a_member_takes_a_day_only_of_the_wikis_pages() {
        let bundle = |files: &[(&str, &str)]| {
            use sha2::{Digest, Sha256};
            let (mut manifest, mut blobs) = (Manifest::new(), BTreeMap::new());
            for (path, text) in files {
                let blob = Blob(Sha256::digest(text.as_bytes()).into());
                manifest.insert(path.to_string(), Version { stamp: Stamp { ms: 0, n: 0, member: "central".into() }, blob: Some(blob), base: None, of: None });
                blobs.insert(blob, text.as_bytes().to_vec());
            }
            encode_bundle(&check(manifest, |_| true).unwrap(), &blobs)
        };
        let day = day_of(&bundle(&[("index.md", "- a\n"), ("team/a.md", "a\n")])).unwrap();
        assert_eq!(day.into_iter().collect::<Vec<_>>(), [("index.md".to_string(), "- a\n".to_string()), ("team/a.md".to_string(), "a\n".to_string())]);
        assert_eq!(day_of(&bundle(&[("team/a.md", "a\n"), ("conflicts/0123456789abcdef.md", "lost\n")])), None);
        assert_eq!(day_of(&bundle(&[("team/a.md", "a\n"), ("team/Bad.md", "bad\n")])), None);
        assert_eq!(day_of(b"not a bundle"), None);
    }

    /// A put is answered only once the head that holds it is on the disk:
    /// two puts within one second are both in the head a host starting
    /// again reads, with no flush between.
    #[tokio::test]
    async fn a_put_is_answered_only_once_its_head_is_on_the_disk() {
        let team = tempfile::tempdir().unwrap();
        let now = moonlet_core::account::now_ms();
        let account = || Ok(Account { team: team.path().to_path_buf(), workspaces: vec!["ws-1".into()], purges: Arc::new(Purges::default()), clock: Log::new("central"), authors: Default::default(), central: true });
        let members = BTreeSet::from(["lap".to_string()]);
        let folders = TeamFolders::default();
        folders.put("wiki", "ws-1", account, |_| {}, "lap".into(), members.clone(), page("team/a.md", "first", now, "lap")).await.unwrap();
        folders.put("wiki", "ws-1", account, |_| {}, "lap".into(), members, page("team/b.md", "second", now + 1, "lap")).await.unwrap();
        let store = Store::open(team.path(), "wiki", "ws-1", &["ws-1".to_string()]).unwrap();
        let head = store.load(&mut Log::new("mini"), now, &Purges::default()).unwrap();
        assert_eq!(head.files.keys().map(String::as_str).collect::<Vec<_>>(), ["team/a.md", "team/b.md"]);
    }

    /// A put whose head cannot be written is refused and takes nothing: a
    /// fetch meanwhile is not given it, and the next put's head, written,
    /// does not hold it.
    #[tokio::test]
    async fn a_put_whose_head_cannot_be_written_is_refused_and_takes_nothing() {
        let team = tempfile::tempdir().unwrap();
        let now = moonlet_core::account::now_ms();
        let account = || Ok(Account { team: team.path().to_path_buf(), workspaces: vec!["ws-1".into()], purges: Arc::new(Purges::default()), clock: Log::new("central"), authors: Default::default(), central: true });
        let members = BTreeSet::from(["lap".to_string()]);
        let folders = TeamFolders::default();
        folders.put("wiki", "ws-1", account, |_| {}, "lap".into(), members.clone(), page("team/a.md", "first", now, "lap")).await.unwrap();
        let head_file = team.path().join(".store/wiki/ws-1/head.json");
        std::fs::remove_file(&head_file).unwrap();
        std::fs::create_dir_all(head_file.join("x")).unwrap();
        assert!(folders.put("wiki", "ws-1", account, |_| {}, "lap".into(), members.clone(), page("team/b.md", "second", now + 1, "lap")).await.is_err());
        let fetched = folders.fetch("wiki", "ws-1", account, |_| {}, BTreeSet::new()).await.unwrap();
        let given = moonlet_core::synced_transfer::decode_bundle(&fetched).unwrap().manifest;
        assert_eq!(given.keys().map(String::as_str).collect::<Vec<_>>(), ["team/a.md"]);
        std::fs::remove_dir_all(&head_file).unwrap();
        folders.put("wiki", "ws-1", account, |_| {}, "lap".into(), members, page("team/c.md", "third", now + 2, "lap")).await.unwrap();
        let store = Store::open(team.path(), "wiki", "ws-1", &["ws-1".to_string()]).unwrap();
        let head = store.load(&mut Log::new("mini"), now, &Purges::default()).unwrap();
        assert_eq!(head.files.keys().map(String::as_str).collect::<Vec<_>>(), ["team/a.md", "team/c.md"]);
    }

    /// A request that fails keeps the folder the host holds: what the
    /// puts before it took stays in the head on the disk, not lost with
    /// the failed request.
    #[tokio::test]
    async fn a_failed_request_keeps_what_the_puts_before_it_took() {
        let team = tempfile::tempdir().unwrap();
        let now = moonlet_core::account::now_ms();
        let account = || Ok(Account { team: team.path().to_path_buf(), workspaces: vec!["ws-1".into()], purges: Arc::new(Purges::default()), clock: Log::new("central"), authors: Default::default(), central: true });
        let members = BTreeSet::from(["lap".to_string()]);
        let folders = TeamFolders::default();
        folders.put("wiki", "ws-1", account, |_| {}, "lap".into(), members.clone(), page("team/a.md", "first", now, "lap")).await.unwrap();
        folders.put("wiki", "ws-1", account, |_| {}, "lap".into(), members.clone(), page("team/b.md", "second", now + 1, "lap")).await.unwrap();
        assert!(folders.put("wiki", "ws-1", account, |_| {}, "lap".into(), members, b"not a bundle".to_vec()).await.is_err());
        let store = Store::open(team.path(), "wiki", "ws-1", &["ws-1".to_string()]).unwrap();
        let head = store.load(&mut Log::new("mini"), now, &Purges::default()).unwrap();
        assert_eq!(head.files.keys().map(String::as_str).collect::<Vec<_>>(), ["team/a.md", "team/b.md"]);
    }

    /// A purge that cannot be applied fails its request, and the folder
    /// stays held: what the puts before it took stays in the head on the
    /// disk.
    #[tokio::test]
    async fn a_purge_that_cannot_be_applied_keeps_what_the_puts_before_it_took() {
        use moonlet_core::synced_folder::Purge;
        use moonlet_proto::types::Stamp;
        let team = tempfile::tempdir().unwrap();
        let now = moonlet_core::account::now_ms();
        let account = |purges: Purges| {
            let team = team.path().to_path_buf();
            move || Ok(Account { team, workspaces: vec!["ws-1".into()], purges: Arc::new(purges), clock: Log::new("central"), authors: Default::default(), central: true })
        };
        let members = BTreeSet::from(["lap".to_string()]);
        let folders = TeamFolders::default();
        folders.put("wiki", "ws-1", account(Purges::default()), |_| {}, "lap".into(), members.clone(), page("team/a.md", "first", now, "lap")).await.unwrap();
        folders.put("wiki", "ws-1", account(Purges::default()), |_| {}, "lap".into(), members, page("team/b.md", "second", now + 1, "lap")).await.unwrap();
        let store_dir = team.path().join(".store/wiki/ws-1");
        let _ = std::fs::remove_file(store_dir.join("lock"));
        std::fs::create_dir_all(store_dir.join("lock/x")).unwrap();
        let purge = Purges::new([Purge::new("wiki", "ws-1", "team/gone.md", Stamp { ms: now, n: 0, member: "central".into() })]);
        assert!(folders.fetch("wiki", "ws-1", account(purge), |_| {}, BTreeSet::new()).await.is_err());
        std::fs::remove_dir_all(store_dir.join("lock")).unwrap();
        let store = Store::open(team.path(), "wiki", "ws-1", &["ws-1".to_string()]).unwrap();
        let head = store.load(&mut Log::new("mini"), now, &Purges::default()).unwrap();
        assert_eq!(head.files.keys().map(String::as_str).collect::<Vec<_>>(), ["team/a.md", "team/b.md"]);
    }

    /// A folder that cannot be opened is refused in fixed words: no path
    /// of this host's goes back to the caller (Kevin a500).
    #[tokio::test]
    async fn a_folder_that_cannot_be_opened_is_refused_with_no_path() {
        use std::os::unix::fs::PermissionsExt;
        let team = tempfile::tempdir().unwrap();
        let account = |workspaces: Vec<String>| {
            let team = team.path().to_path_buf();
            move || Ok(Account { team, workspaces, purges: Arc::new(Purges::default()), clock: Log::new("central"), authors: Default::default(), central: true })
        };
        let folders = TeamFolders::default();
        let unknown = folders.fetch("wiki", "ws-1", account(vec![]), |_| {}, BTreeSet::new()).await.unwrap_err();
        assert_eq!((unknown.code.as_str(), unknown.message.as_str()), ("invalid_params", "this synced folder cannot be opened"));
        std::fs::set_permissions(team.path(), std::fs::Permissions::from_mode(0o500)).unwrap();
        let unwritable = folders.fetch("wiki", "ws-1", account(vec!["ws-1".into()]), |_| {}, BTreeSet::new()).await;
        std::fs::set_permissions(team.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
        let e = unwritable.unwrap_err();
        assert_eq!((e.code.as_str(), e.message.as_str()), ("invalid_params", "this synced folder cannot be opened"));
    }

    /// The central host keeps a delete only for the 30 days the folder
    /// keeps: an older one leaves its head at the next offer taken, so
    /// deletes never fill the folder's 5,000 files (#832).
    #[tokio::test]
    async fn the_central_host_drops_a_delete_older_than_30_days_at_the_next_offer() {
        let team = tempfile::tempdir().unwrap();
        let now = moonlet_core::account::now_ms();
        let day = 86_400_000;
        let old = |path: &str, days: u64| {
            let stamp = Stamp { ms: now - days * day, n: 0, member: "lap".into() };
            (path.to_string(), Version { stamp, blob: None, base: None, of: None })
        };
        let files = Manifest::from([old("team/gone.md", 31), old("team/recent.md", 29)]);
        let mut store = Store::open(team.path(), "wiki", "ws-1", &["ws-1".to_string()]).unwrap();
        store.save_head(&Head { files, ..Head::default() }, now).unwrap();
        let account = || {
            Ok(Account { team: team.path().to_path_buf(), workspaces: vec!["ws-1".into()], purges: Arc::new(Purges::default()), clock: Log::new("central"), authors: Default::default(), central: true })
        };
        let members = BTreeSet::from(["lap".to_string()]);
        let folders = TeamFolders::default();
        folders.put("wiki", "ws-1", account, |_| {}, "lap".into(), members, page("team/a.md", "from lap", now, "lap")).await.unwrap();
        let head = decode_bundle(&folders.fetch("wiki", "ws-1", account, |_| {}, BTreeSet::new()).await.unwrap()).unwrap().manifest;
        assert_eq!(head.keys().map(String::as_str).collect::<Vec<_>>(), ["team/a.md", "team/recent.md"]);
    }

    /// A member whose head and nights are lost keeps no night's copy
    /// until it has taken the central host's tree: an empty one would be
    /// loaded at its next start as its tree (#832).
    #[tokio::test]
    async fn a_member_waiting_to_take_the_central_hosts_tree_keeps_no_night() {
        let team = tempfile::tempdir().unwrap();
        let store = Store::open(team.path(), "wiki", "ws-1", &["ws-1".to_string()]).unwrap();
        std::fs::write(store.dir().join("head.json"), b"{").unwrap();
        let load = || Store::open(team.path(), "wiki", "ws-1", &["ws-1".to_string()]).unwrap().load(&mut Log::new("mini"), 0, &Purges::default());
        assert!(load().is_err_and(|e| moonlet_core::synced_store::needs_resync(&e)));
        let folders = MemberFolders::default();
        let mine = Mine { store, mine: Manifest::new(), night: None, seen: Seen::new(), adopt: true, every_blob: false };
        folders.held.lock().await.insert(("wiki".into(), "ws-1".into()), mine);
        folders.tick(Some("2026-12-12"), true).await;
        assert!(load().is_err_and(|e| moonlet_core::synced_store::needs_resync(&e)), "still lost");
    }

    /// X142: a host just made a member still serves the Macs linked to it:
    /// its own rounds as a member do not make it forget what they sent.
    #[tokio::test]
    async fn a_host_just_made_a_member_keeps_what_the_macs_linked_to_it_sent() {
        let team = tempfile::tempdir().unwrap();
        let now = moonlet_core::account::now_ms();
        let account = || Ok(Account { team: team.path().to_path_buf(), workspaces: vec!["ws-1".into()], purges: Arc::new(Purges::default()), clock: Log::new("mini"), authors: Default::default(), central: false });
        let members = BTreeSet::from(["lap".to_string(), "air".to_string(), "mini".to_string()]);
        let folders = TeamFolders::default();
        folders.put("wiki", "ws-1", account, |_| {}, "air".into(), members, page("team/a.md", "from air", now, "air")).await.unwrap();
        // As its round with its own central host keeps it.
        let mut store = Store::open(team.path(), "wiki", "ws-1", &["ws-1".to_string()]).unwrap();
        store.keep_head(&Head { projects: Some(Default::default()), ..Head::default() }).unwrap();
        let head = decode_bundle(&folders.fetch("wiki", "ws-1", account, |_| {}, BTreeSet::new()).await.unwrap()).unwrap().manifest;
        assert_eq!(head.keys().collect::<Vec<_>>(), ["team/a.md"]);
    }

    /// X142: a host that was the central host, then a member, and is the
    /// central host again, its daemon running all along, starts from its
    /// latest record as a member: a page deleted on another Mac before its
    /// first round does not come back.
    #[tokio::test]
    async fn a_central_host_again_without_a_restart_starts_from_its_latest_record_as_a_member() {
        use moonlet_core::synced_folder::Version;
        let team = tempfile::tempdir().unwrap();
        let shared = team.path().join(".shared/ws-1");
        moonlet_core::team_memory::ensure_wiki_folders(&shared).unwrap();
        let now = moonlet_core::account::now_ms();
        let account = || Ok(Account { team: team.path().to_path_buf(), workspaces: vec!["ws-1".into()], purges: Arc::new(Purges::default()), clock: Log::new("central"), authors: Default::default(), central: true });
        let members = BTreeSet::from(["lap".to_string(), "mini".to_string(), "central".to_string()]);
        let place = || OwnPlace { spot: Spot::Wiki { shared: shared.clone(), projects: vec![], index_dir: team.path().to_path_buf(), index_name: "index.json".into() } };
        let folders = TeamFolders::default();
        let own_round = || folders.own_round(&WIKI, "ws-1", account, |_| {}, place(), members.clone(), "central".into());
        for (path, text, ms) in [("index.md", "- wiki", now), ("team/a.md", "first", now + 1)] {
            folders.put("wiki", "ws-1", account, |_| {}, "lap".into(), members.clone(), page(path, text, ms, "lap")).await.unwrap();
        }
        own_round().await.unwrap();
        assert_eq!(std::fs::read_to_string(shared.join("wiki/team/a.md")).unwrap(), "first");

        // A member of mini for a while: its page is another version now.
        let mut store = Store::open(team.path(), "wiki", "ws-1", &["ws-1".to_string()]).unwrap();
        let mut head = store.load(&mut Log::new("central"), now, &Purges::default()).unwrap();
        let second = Stamp { ms: now + 2, n: 0, member: "mini".into() };
        let blob = store.put(b"second").unwrap();
        head.files.insert("team/a.md".into(), Version { stamp: second.clone(), blob: Some(blob), base: None, of: None });
        store.keep_head(&Head { files: head.files, projects: Some(Default::default()), ..Head::default() }).unwrap();
        std::fs::write(shared.join("wiki/team/a.md"), "second").unwrap();

        let gone = Version { stamp: Stamp { ms: now + 3, n: 0, member: "lap".into() }, blob: None, base: Some(second), of: None };
        let deleted = encode_bundle(&check(Manifest::from([("team/a.md".to_string(), gone)]), |_| true).unwrap(), &BTreeMap::new());
        folders.put("wiki", "ws-1", account, |_| {}, "lap".into(), members.clone(), deleted).await.unwrap();
        own_round().await.unwrap();
        assert!(!shared.join("wiki/team/a.md").exists());
        let head = decode_bundle(&folders.fetch("wiki", "ws-1", account, |_| {}, BTreeSet::new()).await.unwrap()).unwrap().manifest;
        assert_eq!(head["team/a.md"].blob, None);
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
        let account = || {
            Ok(Account {
                team: team.path().to_path_buf(),
                workspaces: vec!["ws-1".into()],
                purges: Arc::new(Purges::default()),
                clock: clock.lock().unwrap().clock_fork(),
                authors: Default::default(),
                central: true,
            })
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
