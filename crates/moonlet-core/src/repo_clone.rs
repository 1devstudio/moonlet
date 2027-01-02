//! Adding a project from GitHub (X59): looking a repository up with gh or
//! git, the user's repositories, where a clone goes, and the clone itself
//! with git's progress.

use crate::open_files::ChildLimit;
use anyhow::{Context, Result, bail};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use moonlet_proto::types::{
    CloneStep, CloneTarget, GhStatus, ProjectIdentity, RepoHeld, RepoInfo, RepoSummary,
};
use tokio::io::AsyncReadExt;
use tokio::process::Command;

use crate::git::{self, run_raw};
use crate::terminal::expand_home;
use serde_json::Value;

/// `owner/name` when `repo` is one: letters, digits, `.`, `-` and `_`,
/// not starting with `-`, so it can never become an option of gh or git.
pub fn checked_repo(repo: &str) -> Result<&str> {
    let part = |p: &str| {
        !p.is_empty()
            && !p.starts_with('-')
            && p.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
    };
    match repo.split_once('/') {
        Some((owner, name)) if part(owner) && part(name) => Ok(repo),
        _ => bail!("not a GitHub repository: {repo}"),
    }
}

/// The SSH address the user typed for `repo`, when it is
/// `git@github.com:<repo>` with or without `.git`.
pub fn checked_ssh<'a>(ssh: &'a str, repo: &str) -> Result<&'a str> {
    let path = ssh.strip_prefix("git@github.com:");
    match path.map(|p| p.strip_suffix(".git").unwrap_or(p)) {
        Some(p) if p == repo && checked_repo(p).is_ok() => Ok(ssh),
        _ => bail!("not an SSH address of {repo}: {ssh}"),
    }
}

/// Both checks, for a repository and the SSH address typed for it.
pub fn checked_ref(repo: &str, ssh: Option<&str>) -> Result<()> {
    checked_repo(repo)?;
    if let Some(ssh) = ssh {
        checked_ssh(ssh, repo)?;
    }
    Ok(())
}

/// A JSON string that is there and not empty.
fn json_text(v: &Value) -> Option<String> {
    v.as_str().filter(|s| !s.is_empty()).map(String::from)
}

/// The active github.com account in `gh auth status`'s output: the one
/// marked active, or with older gh, which marks none, the first. `None`
/// when no account is signed in.
pub fn parse_login(status: &str) -> Option<String> {
    let mut accounts: Vec<(bool, String)> = Vec::new();
    for line in status
        .lines()
        .map(|l| l.trim().trim_start_matches(['✓', '-', ' ']))
    {
        if let Some(rest) = line.strip_prefix("Logged in to github.com account ") {
            let login = rest.split_whitespace().next().unwrap_or_default();
            accounts.push((false, login.to_string()));
        } else if line == "Active account: true"
            && let Some(a) = accounts.last_mut()
        {
            a.0 = true;
        }
    }
    let active = accounts.iter().find(|a| a.0).or(accounts.first())?;
    Some(active.1.clone())
}

/// The JSON fields `gh repo view` is asked for.
pub const VIEW_FIELDS: &str =
    "name,nameWithOwner,description,isPrivate,defaultBranchRef,pushedAt,diskUsage";

/// A repository's details from `gh repo view --json VIEW_FIELDS`.
pub fn parse_repo_view(json: &[u8]) -> Result<RepoInfo> {
    let v: Value = serde_json::from_slice(json).context("gh repo view gave no JSON")?;
    Ok(RepoInfo {
        repo: json_text(&v["nameWithOwner"]).context("gh repo view gave no nameWithOwner")?,
        private: v["isPrivate"].as_bool(),
        description: json_text(&v["description"]),
        default_branch: json_text(&v["defaultBranchRef"]["name"]),
        pushed_at: json_text(&v["pushedAt"]),
        disk_kb: v["diskUsage"].as_u64(),
        url: None,
    })
}

/// A repository found through `git ls-remote --symref <url> HEAD`, which
/// gh's absence leaves as the only way to look a public one up.
pub fn parse_ls_remote(repo: &str, out: &str) -> RepoInfo {
    let default_branch = out.lines().find_map(|l| {
        let (target, name) = l.strip_prefix("ref: refs/heads/")?.split_once('\t')?;
        (name == "HEAD").then(|| target.to_string())
    });
    RepoInfo {
        repo: repo.into(),
        private: None,
        description: None,
        default_branch,
        pushed_at: None,
        disk_kb: None,
        url: None,
    }
}

/// What `gh api` is asked for to list the user's repositories, most
/// recently pushed first, and the `--jq` that trims each to what the list
/// shows.
pub const LIST_PATH: &str =
    "user/repos?affiliation=owner,collaborator,organization_member&sort=pushed&per_page=100";
pub const LIST_JQ: &str = "[.[] | {full_name, description, private, pushed_at}]";

/// A project of this host whose `origin` is a GitHub repository, and the
/// sections that hold it.
#[derive(Debug, Clone, PartialEq)]
pub struct RepoProject {
    /// `owner/name`, in any case.
    pub repo: String,
    pub path: String,
    pub sections: Vec<String>,
}

/// The user's repositories from `gh api LIST_PATH --jq LIST_JQ`. `projects`
/// are this host's projects that sit on GitHub; a repository is `added` when
/// one has it as `origin`, and lists each of those projects with its sections.
pub fn parse_repo_list(json: &[u8], projects: &[RepoProject]) -> Result<Vec<RepoSummary>> {
    let v: Value = serde_json::from_slice(json).context("gh api gave no JSON")?;
    Ok(v.as_array()
        .into_iter()
        .flatten()
        .filter_map(|r| {
            let repo = json_text(&r["full_name"])?;
            let held: Vec<&RepoProject> = projects
                .iter()
                .filter(|p| p.repo.eq_ignore_ascii_case(&repo))
                .collect();
            Some(RepoSummary {
                added: !held.is_empty(),
                projects: held
                    .iter()
                    .map(|p| RepoHeld {
                        path: p.path.clone(),
                        sections: p.sections.clone(),
                    })
                    .collect(),
                description: json_text(&r["description"]),
                private: r["private"].as_bool().unwrap_or(false),
                pushed_at: json_text(&r["pushed_at"]),
                repo,
            })
        })
        .collect())
}

/// One progress report of `git clone --progress`.
#[derive(Debug, Clone, PartialEq)]
pub struct Progress {
    pub step: CloneStep,
    pub current: u64,
    pub total: u64,
    pub size: Option<String>,
    pub speed: Option<String>,
}

/// A segment of git's progress output, between two `\r` or `\n`:
/// `remote: Counting objects:  42% (1233/2935)`,
/// `Receiving objects:  64% (8213/12840), 21.40 MiB | 6.20 MiB/s` or
/// `Resolving deltas: 100% (8381/8381), done.`. Other lines give `None`.
pub fn parse_progress(segment: &str) -> Option<Progress> {
    let line = segment.trim();
    let (step, rest) = [
        ("remote: Counting objects:", CloneStep::Counting),
        ("Receiving objects:", CloneStep::Receiving),
        ("Resolving deltas:", CloneStep::Resolving),
    ]
    .into_iter()
    .find_map(|(label, step)| Some((step, line.strip_prefix(label)?)))?;
    // `  64% (8213/12840), 21.40 MiB | 6.20 MiB/s, done.`
    let (counts, tail) = rest.split_once('(')?.1.split_once(')')?;
    let (current, total) = counts.split_once('/')?;
    let transfer = tail
        .trim_start_matches(", ")
        .trim_end_matches("done.")
        .trim_end_matches(", ");
    let (size, speed) = match transfer.split_once(" | ") {
        Some((size, speed)) => (
            Some(size.trim().to_string()),
            Some(speed.trim().to_string()),
        ),
        None => (None, None),
    };
    Some(Progress {
        step,
        current: current.parse().ok()?,
        total: total.parse().ok()?,
        size,
        speed,
    })
}

/// The `owner/name` of a github.com remote URL: https, `ssh://` or
/// scp-like `git@github.com:owner/name.git`.
pub fn origin_repo(url: &str) -> Option<String> {
    let url = url.trim();
    let path = match url.strip_prefix("git@github.com:") {
        Some(path) => path,
        None => {
            let rest = url.split_once("://")?.1;
            let (authority, path) = rest.split_once('/')?;
            if authority.rsplit('@').next()? != "github.com" {
                return None;
            }
            path
        }
    };
    let path = path.trim_end_matches('/');
    let repo = path.strip_suffix(".git").unwrap_or(path);
    checked_repo(repo).ok().map(String::from)
}

/// The folder `parent`/`name` a clone of `repo` would go to. `parent`
/// may start with `~`, and must then be a full path; `name` is one folder.
pub fn clone_dest(parent: &str, name: &str) -> Result<PathBuf> {
    let parent = expand_home(parent.trim());
    if !parent.is_absolute() {
        bail!("Clone into needs a full path, like ~/moonlet");
    }
    match name.trim() {
        "" => bail!("The folder name cannot be empty"),
        "." | ".." => bail!("The folder name cannot be . or .."),
        n if n.contains('/') => bail!("The folder name cannot hold /"),
        n => Ok(parent.join(n)),
    }
}

/// What is at the folder a clone of `repo` would go to.
pub async fn clone_target(repo: &str, parent: &str, name: &str) -> Result<CloneTarget> {
    let (mut target, own_repo) = target_at(parent, name).await?;
    if own_repo {
        let origin = git::origin_url(Path::new(&target.path)).await;
        target.same_repo = origin
            .and_then(|u| origin_repo(&u))
            .is_some_and(|r| r.eq_ignore_ascii_case(repo));
    }
    Ok(target)
}

/// What is at the folder a clone of the project `want` would go to (X70):
/// `same_repo` when it is a copy of that project.
pub async fn origin_clone_target(
    want: &ProjectIdentity,
    parent: &str,
    name: &str,
) -> Result<CloneTarget> {
    let (mut target, own_repo) = target_at(parent, name).await?;
    if own_repo {
        let found = crate::identity::identity(Path::new(&target.path)).await;
        target.same_repo = crate::identity::same_project(&found, want);
    }
    Ok(target)
}

/// The folder at `parent`/`name`, without `same_repo`, and whether it is a
/// repository's own top folder.
async fn target_at(parent: &str, name: &str) -> Result<(CloneTarget, bool)> {
    let path = clone_dest(parent, name)?;
    let exists = path.exists();
    // Only a repository's own top folder counts, not a folder inside one.
    let own_repo = match git::toplevel(&path).await {
        Ok(top) if exists => same_folder(&top, &path),
        _ => false,
    };
    let branch = if own_repo {
        git::git_text(&path, &["symbolic-ref", "--short", "HEAD"])
            .await
            .ok()
    } else {
        None
    };
    let name = name.trim();
    let free_name = std::iter::once(name.to_string())
        .chain((2..).map(|n| format!("{name}-{n}")))
        .find(|n| !path.with_file_name(n).exists())
        .unwrap_or_default();
    Ok((
        CloneTarget {
            path: path.display().to_string(),
            exists,
            same_repo: false,
            branch,
            free_name,
        },
        own_repo,
    ))
}

fn same_folder(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

/// What a failed clone or lookup says: git's last `fatal:` line without
/// the prefix, else its last line.
pub fn failure_reason(stderr: &str) -> String {
    let lines: Vec<&str> = stderr
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    lines
        .iter()
        .rev()
        .find_map(|l| l.strip_prefix("fatal: "))
        .or(lines.last().copied())
        .unwrap_or("it ended without saying why")
        .to_string()
}

/// gh on this host: installed, and the signed-in account.
pub async fn gh_status() -> GhStatus {
    let args = ["auth", "status", "--hostname", "github.com"];
    match run_raw("gh", Path::new("/"), &args, None, Duration::from_secs(30)).await {
        // gh before 2.40 prints it to stderr.
        Ok(out) => GhStatus {
            installed: true,
            login: parse_login(&format!(
                "{}\n{}",
                String::from_utf8_lossy(&out.stdout),
                out.stderr
            )),
        },
        Err(_) => GhStatus {
            installed: false,
            login: None,
        },
    }
}

fn https_url(repo: &str) -> String {
    format!("https://github.com/{repo}.git")
}

/// Runs `program` and gives its stdout, or fails with why it failed.
async fn run_ok(program: &str, args: &[&str]) -> Result<Vec<u8>> {
    let out = run_raw(program, Path::new("/"), args, None, Duration::from_secs(60)).await?;
    if out.status != 0 {
        bail!("{}", failure_reason(&out.stderr));
    }
    Ok(out.stdout)
}

/// `repo`'s details: from gh when it is signed in, else whether git can
/// read it (a public repository, or one the SSH address reaches).
pub async fn lookup(repo: &str, ssh: Option<&str>) -> Result<RepoInfo> {
    checked_ref(repo, ssh)?;
    if gh_status().await.login.is_some() {
        return parse_repo_view(
            &run_ok("gh", &["repo", "view", repo, "--json", VIEW_FIELDS]).await?,
        );
    }
    let url = ssh.map_or_else(|| https_url(repo), String::from);
    let out = run_ok("git", &["ls-remote", "--symref", &url, "HEAD"]).await?;
    Ok(parse_ls_remote(repo, &String::from_utf8_lossy(&out)))
}

/// A project identity's normalized origin, `host[:port]/path` (X70), read
/// once. It comes from another member's changes, so only this shape is
/// accepted, and nothing else may reach git: a host of letters, digits,
/// `.`, `-` and `_` (or a bracketed IPv6 address), a port of digits, and
/// path segments of letters, digits, `.`, `_`, `~` and `-`, none empty,
/// `.` or `..`, or starting with `-`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Origin<'a> {
    pub host: &'a str,
    pub port: Option<&'a str>,
    pub path: &'a str,
}

impl<'a> Origin<'a> {
    pub fn parse(origin: &'a str) -> Result<Self> {
        Self::read(origin).with_context(|| format!("not a project origin: {origin}"))
    }

    fn read(origin: &'a str) -> Option<Self> {
        let (hostport, path) = origin.split_once('/')?;
        let (host, port) = match hostport.strip_prefix('[') {
            // `[::1]` or `[::1]:2222`.
            Some(v6) => {
                let (inner, rest) = v6.split_once(']')?;
                let inner_ok = !inner.is_empty()
                    && inner.bytes().all(|b| b.is_ascii_hexdigit() || b":.".contains(&b));
                if !inner_ok {
                    return None;
                }
                let port = match rest {
                    "" => None,
                    r => Some(r.strip_prefix(':')?),
                };
                (&hostport[..inner.len() + 2], port)
            }
            None => {
                let (host, port) = match hostport.split_once(':') {
                    Some((h, p)) => (h, Some(p)),
                    None => (hostport, None),
                };
                let host_ok = !host.is_empty()
                    && !host.starts_with(['-', '.'])
                    && host
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b".-_".contains(&b));
                if !host_ok {
                    return None;
                }
                (host, port)
            }
        };
        let port_ok = port.is_none_or(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()));
        let path_ok = path.split('/').all(|seg| {
            !seg.is_empty()
                && seg != "."
                && seg != ".."
                && !seg.starts_with('-')
                && seg
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._~-".contains(&b))
        });
        (port_ok && path_ok).then_some(Origin { host, port, path })
    }

    /// The folder name a clone starts with: the last path segment.
    pub fn name(&self) -> &'a str {
        self.path.rsplit('/').next().unwrap_or(self.path)
    }

    /// `owner/name` of an origin on github.com with just those two parts,
    /// which gh can look up and clone.
    pub fn github_repo(&self) -> Option<&'a str> {
        (self.host == "github.com" && self.port.is_none())
            .then(|| checked_repo(self.path).ok())
            .flatten()
    }

    /// The addresses a clone is tried from, in order: SSH, then HTTPS; on
    /// github.com HTTPS first, as X59 clones public repositories that way.
    /// The scheme of the member's own remote is not in the log, so a port
    /// may be either one's: HTTPS is also tried on its own port.
    pub fn urls(&self) -> Vec<String> {
        let Origin { host, port, path } = *self;
        let hostport = port.map_or_else(|| host.to_string(), |p| format!("{host}:{p}"));
        let ssh = if port.is_some() || host.starts_with('[') {
            format!("ssh://git@{hostport}/{path}.git")
        } else {
            format!("git@{host}:{path}.git")
        };
        let https = format!("https://{hostport}/{path}.git");
        let mut urls = if self.github_repo().is_some() {
            vec![https, ssh]
        } else {
            vec![ssh, https]
        };
        if port.is_some() {
            urls.push(format!("https://{host}/{path}.git"));
        }
        urls
    }
}

/// `root` when it is a commit id as git prints it: 40 or 64 lowercase hex
/// digits, so the clone's own root compares equal.
pub fn checked_root(root: &str) -> Result<&str> {
    if matches!(root.len(), 40 | 64) && root.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) {
        Ok(root)
    } else {
        bail!("not a root commit: {root}")
    }
}

/// Why git could not reach an address: the line before git's first
/// `fatal:`, where ssh says what went wrong, else that `fatal:` line.
pub fn reach_reason(stderr: &str) -> String {
    let lines: Vec<&str> = stderr
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    let fatal = lines.iter().position(|l| l.starts_with("fatal: "));
    let said = fatal
        .and_then(|i| {
            lines[..i]
                .iter()
                .rev()
                .find(|l| !l.starts_with("Warning: ") && !l.starts_with("Load key "))
        })
        .copied();
    said.map(String::from)
        .or_else(|| fatal.map(|i| lines[i]["fatal: ".len()..].to_string()))
        .unwrap_or_else(|| failure_reason(stderr))
}

/// Where a clone of `origin` may come from: `url`, one of its own
/// addresses, or gh for github.com when `url` is none, so the app cannot
/// pick another.
pub fn checked_source(origin: &str, url: Option<&str>) -> Result<()> {
    let o = Origin::parse(origin)?;
    match url {
        None if o.github_repo().is_some() => Ok(()),
        None => bail!("{origin} is not on GitHub: pick one of its addresses"),
        Some(url) if o.urls().iter().any(|u| u == url) => Ok(()),
        Some(url) => bail!("{url} is not an address of {origin}"),
    }
}

/// What `program` runs a clone of `origin` from `url` into `dest` with,
/// once [`checked_source`] allows it.
pub fn origin_clone_command(
    origin: &str,
    url: Option<&str>,
    dest: &str,
) -> Result<(&'static str, Vec<String>)> {
    checked_source(origin, url)?;
    Ok(match (url, Origin::parse(origin)?.github_repo()) {
        (Some(url), _) => (
            "git",
            vec!["clone".into(), "--progress".into(), url.into(), dest.into()],
        ),
        (None, repo) => clone_command(repo.unwrap_or_default(), None, true, dest),
    })
}

/// Batch mode for ssh, so an unknown host or a missing key fails at once
/// instead of waiting on a prompt nobody sees, and a host that never
/// answers gives up after 10 s; unless the user has an ssh command of their
/// own (in the environment or any git config), which git would otherwise
/// lose.
async fn batch_ssh() -> Vec<(&'static str, &'static str)> {
    let own_env = ["GIT_SSH_COMMAND", "GIT_SSH"]
        .iter()
        .any(|v| std::env::var_os(v).is_some());
    let own_config = run_raw(
        "git",
        Path::new("/"),
        &["config", "--get", "core.sshCommand"],
        None,
        Duration::from_secs(10),
    )
    .await
    .is_ok_and(|o| o.status == 0);
    if own_env || own_config {
        Vec::new()
    } else {
        vec![("GIT_SSH_COMMAND", "ssh -o BatchMode=yes -o ConnectTimeout=10")]
    }
}

/// `origin`'s default branch and the address that reached it: through gh
/// for a github.com repository when gh is signed in, else the first of
/// its addresses git can read. When none answers, the error has one line
/// per address tried, with why it failed, a timeout included.
pub async fn lookup_origin(origin: &str) -> Result<RepoInfo> {
    let o = Origin::parse(origin)?;
    if let Some(repo) = o.github_repo()
        && gh_status().await.login.is_some()
        && let Ok(out) = run_ok("gh", &["repo", "view", repo, "--json", VIEW_FIELDS]).await
    {
        let mut info = parse_repo_view(&out)?;
        info.repo = origin.into();
        return Ok(info);
    }
    let env = batch_ssh().await;
    let mut failed = Vec::new();
    for url in o.urls() {
        let out = crate::git::run_raw_env(
            "git",
            Path::new("/"),
            &["ls-remote", "--symref", &url, "HEAD"],
            &env,
            None,
            Duration::from_secs(60),
        )
        .await;
        match out {
            Ok(out) if out.status == 0 => {
                let mut info = parse_ls_remote(origin, &String::from_utf8_lossy(&out.stdout));
                info.url = Some(url);
                return Ok(info);
            }
            Ok(out) => failed.push(format!("{url}: {}", reach_reason(&out.stderr))),
            Err(e) => failed.push(format!("{url}: {e:#}")),
        }
    }
    bail!("{}", failed.join("\n"))
}

/// The `owner/name` each folder's `origin` points at, for those on GitHub,
/// with the folder.
pub async fn folder_repos(folders: &[String]) -> Vec<(String, String)> {
    let mut repos = Vec::new();
    for folder in folders {
        if let Some(repo) = git::origin_url(Path::new(folder))
            .await
            .and_then(|u| origin_repo(&u))
        {
            repos.push((repo, folder.clone()));
        }
    }
    repos
}

/// The signed-in user's repositories, most recently pushed first. `added`
/// as in `parse_repo_list`.
pub async fn user_repos(added: &[RepoProject]) -> Result<Vec<RepoSummary>> {
    parse_repo_list(
        &run_ok("gh", &["api", LIST_PATH, "--jq", LIST_JQ]).await?,
        added,
    )
}

/// The program and arguments that clone `repo` into `dest`.
pub fn clone_command(
    repo: &str,
    ssh: Option<&str>,
    gh_signed_in: bool,
    dest: &str,
) -> (&'static str, Vec<String>) {
    match ssh {
        None if gh_signed_in => (
            "gh",
            ["repo", "clone", repo, dest, "--", "--progress"]
                .map(String::from)
                .to_vec(),
        ),
        _ => {
            let url = ssh.map_or_else(|| https_url(repo), String::from);
            (
                "git",
                vec!["clone".into(), "--progress".into(), url, dest.into()],
            )
        }
    }
}

/// Kills the clone's process group when dropped before the clone exited:
/// gh runs git as its own child, which killing gh alone would leave
/// writing into the folder.
pub(crate) struct KillGroupOnDrop(Option<u32>);

impl KillGroupOnDrop {
    pub(crate) fn new(pid: Option<u32>) -> Self {
        Self(pid)
    }

    /// For a child that exited: its group id may soon belong to another
    /// process.
    pub(crate) fn disarm(&mut self) {
        self.0 = None;
    }
}

impl Drop for KillGroupOnDrop {
    fn drop(&mut self) {
        if let Some(pid) = self.0 {
            let _ = nix::sys::signal::killpg(
                nix::unistd::Pid::from_raw(pid as i32),
                nix::sys::signal::Signal::SIGKILL,
            );
        }
    }
}

/// Clones `repo` into `dest`, which must not exist, handing each new
/// progress report to `on_progress`. With gh signed in and no SSH address
/// it runs `gh repo clone`, so private repositories clone with gh's
/// sign-in; else `git clone` of the SSH address or the https URL.
/// Dropping the future stops the clone; the caller removes the folder.
pub async fn clone(
    repo: &str,
    ssh: Option<&str>,
    gh_signed_in: bool,
    dest: &Path,
    on_progress: impl FnMut(Progress),
) -> Result<()> {
    checked_ref(repo, ssh)?;
    let (program, args) = clone_command(repo, ssh, gh_signed_in, &dest.display().to_string());
    run_clone(program, args, &batch_ssh().await, dest, on_progress).await
}

/// Clones a project's `origin` from `url`, one of its addresses, or with
/// gh when `url` is none (X70). As [`clone`] otherwise.
pub async fn clone_origin(
    origin: &str,
    url: Option<&str>,
    dest: &Path,
    on_progress: impl FnMut(Progress),
) -> Result<()> {
    let (program, args) = origin_clone_command(origin, url, &dest.display().to_string())?;
    run_clone(program, args, &batch_ssh().await, dest, on_progress).await
}

/// How long a clone may print nothing on stderr before it is stopped. Any
/// output starts the time again, so a slow clone that keeps reporting goes
/// on: there is no limit on the whole.
const CLONE_SILENCE: Duration = Duration::from_secs(120);

/// How long the output a clone left in its pipe is read once it exited, as
/// a process it left behind may hold the pipe open for ever.
const CLONE_DRAIN: Duration = Duration::from_secs(2);

async fn run_clone(
    program: &str,
    args: Vec<String>,
    env: &[(&str, &str)],
    dest: &Path,
    on_progress: impl FnMut(Progress),
) -> Result<()> {
    run_clone_watched(program, args, env, dest, CLONE_SILENCE, on_progress).await
}

/// [`run_clone`] with the silence a clone may keep as a parameter.
async fn run_clone_watched(
    program: &str,
    args: Vec<String>,
    env: &[(&str, &str)],
    dest: &Path,
    silence: Duration,
    mut on_progress: impl FnMut(Progress),
) -> Result<()> {
    if !dest.is_absolute() {
        bail!("{} is not a full path", dest.display());
    }
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("cannot create {}", parent.display()))?;
    }
    let mut cmd = Command::new(program);
    cmd.original_open_files();
    cmd.args(args).envs(env.iter().copied());
    for var in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_INDEX_FILE",
        "GIT_OBJECT_DIRECTORY",
        "GIT_COMMON_DIR",
    ] {
        cmd.env_remove(var);
    }
    cmd.current_dir(dest.parent().unwrap_or(Path::new("/")))
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .process_group(0)
        .kill_on_drop(true);
    let mut child = cmd.spawn().context("cannot run the clone")?;
    let mut group = KillGroupOnDrop(child.id());
    let mut stderr = child.stderr.take().context("no stderr")?;
    let mut text = String::new();
    let mut buf = [0u8; 4096];
    let mut pending = String::new();
    let mut last: Option<Progress> = None;
    let mut exit = None;
    let mut drain_end = None;
    loop {
        // After the program exited, only what it left in the pipe is read.
        let until = drain_end.unwrap_or_else(|| tokio::time::Instant::now() + silence);
        tokio::select! {
            biased;
            // The program's exit ends the clone, not the end of its output,
            // which a process it left behind may still hold.
            status = child.wait(), if exit.is_none() => {
                exit = Some(status?);
                // Exited: its group id may soon belong to another process.
                group.disarm();
                drain_end = Some(tokio::time::Instant::now() + CLONE_DRAIN);
            }
            read = tokio::time::timeout_at(until, stderr.read(&mut buf)) => {
                let Ok(read) = read else {
                    if exit.is_some() {
                        break;
                    }
                    // Its whole group, as the drop does: gh's git is its own child.
                    drop(group);
                    let _ = child.wait().await;
                    bail!(
                        "The clone stopped: nothing came from the server for {} minutes. \
                         Check the network or your access to the repository, and try again.",
                        CLONE_SILENCE.as_secs() / 60
                    );
                };
                let n = read?;
                if n == 0 {
                    break;
                }
                let chunk = String::from_utf8_lossy(&buf[..n]);
                text.push_str(&chunk);
                pending.push_str(&chunk);
                // Hand on whole segments; keep the unfinished one for the next read.
                while let Some(end) = pending.find(['\r', '\n']) {
                    let segment: String = pending.drain(..=end).collect();
                    if let Some(p) = parse_progress(&segment)
                        && last.as_ref() != Some(&p)
                    {
                        last = Some(p.clone());
                        on_progress(p);
                    }
                }
            }
        }
    }
    let status = match exit {
        Some(status) => status,
        None => {
            let status = child.wait().await?;
            group.disarm();
            status
        }
    };
    if !status.success() {
        bail!("{}", failure_reason(&text.replace('\r', "\n")));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> String {
        std::fs::read_to_string(format!(
            "{}/tests/fixtures/{name}",
            env!("CARGO_MANIFEST_DIR")
        ))
        .unwrap()
    }

    #[test]
    fn accepts_only_plain_owner_and_name() {
        assert_eq!(checked_repo("acme/storefront").unwrap(), "acme/storefront");
        assert_eq!(
            checked_repo("sam-rivera/store_locator.js").unwrap(),
            "sam-rivera/store_locator.js"
        );
        for bad in [
            "storefront",
            "acme/store front",
            "-acme/storefront",
            "acme/-u",
            "acme/storefront/x",
            "acme/",
            "/storefront",
            "acme/st;rm",
            "",
        ] {
            assert_eq!(
                checked_repo(bad).unwrap_err().to_string(),
                format!("not a GitHub repository: {bad}"),
                "{bad}"
            );
        }
    }

    #[test]
    fn accepts_only_the_github_ssh_address_of_the_repository() {
        for ok in [
            "git@github.com:acme/storefront.git",
            "git@github.com:acme/storefront",
        ] {
            assert_eq!(checked_ssh(ok, "acme/storefront").unwrap(), ok);
        }
        for bad in [
            "git@github.com:acme/other.git",
            "git@gitlab.com:acme/storefront.git",
            "-oProxyCommand=x git@github.com:acme/storefront",
            "ssh://git@github.com/acme/storefront.git",
        ] {
            assert_eq!(
                checked_ssh(bad, "acme/storefront").unwrap_err().to_string(),
                format!("not an SSH address of acme/storefront: {bad}"),
                "{bad}"
            );
        }
    }

    #[test]
    fn reads_the_signed_in_login_from_gh_auth_status() {
        assert_eq!(
            parse_login(&fixture("gh-auth-status.txt")).as_deref(),
            Some("sam-rivera")
        );
        assert_eq!(parse_login(&fixture("gh-auth-status-signed-out.txt")), None);
        let two = "github.com\n  ✓ Logged in to github.com account old-one (keyring)\n  - Active account: false\n  ✓ Logged in to github.com account alex-kim (keyring)\n  - Active account: true\n";
        assert_eq!(parse_login(two).as_deref(), Some("alex-kim"));
    }

    #[test]
    fn reads_a_repository_from_gh_repo_view() {
        assert_eq!(
            parse_repo_view(fixture("gh-repo-view.json").as_bytes()).unwrap(),
            RepoInfo {
                repo: "acme/storefront".into(),
                private: Some(false),
                description: Some("Next.js storefront for the Acme shop".into()),
                default_branch: Some("main".into()),
                pushed_at: Some("2026-10-21T10:08:17Z".into()),
                disk_kb: Some(4911),
                url: None,
            }
        );
        // An empty repository: no branch, no description.
        assert_eq!(
            parse_repo_view(fixture("gh-repo-view-empty.json").as_bytes()).unwrap(),
            RepoInfo {
                repo: "acme/empty".into(),
                private: Some(true),
                description: None,
                default_branch: None,
                pushed_at: Some("2026-10-18T12:12:49Z".into()),
                disk_kb: Some(0),
                url: None,
            }
        );
    }

    #[test]
    fn reads_the_default_branch_from_git_ls_remote() {
        assert_eq!(
            parse_ls_remote("acme/storefront", &fixture("git-ls-remote-symref.txt")),
            RepoInfo {
                repo: "acme/storefront".into(),
                private: None,
                description: None,
                default_branch: Some("main".into()),
                pushed_at: None,
                disk_kb: None,
                url: None,
            }
        );
        assert_eq!(parse_ls_remote("acme/empty", "").default_branch, None);
    }

    #[test]
    fn lists_the_users_repositories_and_marks_those_already_added() {
        let list = parse_repo_list(
            fixture("gh-user-repos.json").as_bytes(),
            &[RepoProject {
                repo: "ACME/Payments-API".into(),
                path: "/Users/sam/code/payments-api".into(),
                sections: vec!["s-work".into()],
            }],
        )
        .unwrap();
        let summary =
            |repo: &str, description: Option<&str>, private: bool, pushed_at: &str, added: bool| {
                RepoSummary {
                    repo: repo.into(),
                    description: description.map(String::from),
                    private,
                    pushed_at: Some(pushed_at.into()),
                    added,
                    projects: if added {
                        vec![RepoHeld {
                            path: "/Users/sam/code/payments-api".into(),
                            sections: vec!["s-work".into()],
                        }]
                    } else {
                        vec![]
                    },
                }
            };
        assert_eq!(
            list,
            [
                summary(
                    "acme/storefront",
                    Some("Next.js storefront for the Acme shop"),
                    true,
                    "2026-10-21T15:26:07Z",
                    false
                ),
                summary(
                    "acme/storefront-admin",
                    Some("Back office for orders and catalogue"),
                    true,
                    "2026-10-21T15:25:39Z",
                    false
                ),
                summary(
                    "acme/payments-api",
                    None,
                    true,
                    "2026-10-21T15:25:19Z",
                    true
                ),
                summary(
                    "sam-rivera/store-locator",
                    Some("Map widget for physical store finder"),
                    false,
                    "2026-10-21T15:13:16Z",
                    false
                ),
            ]
        );
    }

    #[test]
    fn a_repository_in_two_projects_lists_each_with_its_sections() {
        let project = |path: &str, sections: &[&str]| RepoProject {
            repo: "acme/storefront".into(),
            path: path.into(),
            sections: sections.iter().map(|s| s.to_string()).collect(),
        };
        let list = parse_repo_list(
            fixture("gh-user-repos.json").as_bytes(),
            &[
                project("/Users/sam/code/storefront", &["s-work"]),
                project("/Users/sam/code/storefront-2", &["s-play", "s-studio"]),
            ],
        )
        .unwrap();
        let shop = &list[0];
        assert_eq!(shop.repo, "acme/storefront");
        assert!(shop.added);
        assert_eq!(
            shop.projects,
            [
                RepoHeld {
                    path: "/Users/sam/code/storefront".into(),
                    sections: vec!["s-work".into()]
                },
                RepoHeld {
                    path: "/Users/sam/code/storefront-2".into(),
                    sections: vec!["s-play".into(), "s-studio".into()]
                },
            ]
        );
    }

    #[test]
    fn reads_the_steps_of_git_clone_progress() {
        let out = fixture("git-clone-progress.txt");
        let all: Vec<Progress> = out.split(['\r', '\n']).filter_map(parse_progress).collect();
        let p = |step, current, total, size: Option<&str>, speed: Option<&str>| Progress {
            step,
            current,
            total,
            size: size.map(String::from),
            speed: speed.map(String::from),
        };
        assert_eq!(
            all.first(),
            Some(&p(CloneStep::Counting, 1, 2935, None, None))
        );
        assert!(all.contains(&p(CloneStep::Counting, 2935, 2935, None, None)));
        assert!(all.contains(&p(CloneStep::Receiving, 591, 11818, None, None)));
        assert!(all.contains(&p(
            CloneStep::Receiving,
            11818,
            11818,
            Some("5.20 MiB"),
            Some("10.82 MiB/s")
        )));
        assert_eq!(
            all.last(),
            Some(&p(CloneStep::Resolving, 8381, 8381, None, None))
        );
        // Compressing, the totals and git's own lines are not steps.
        for line in [
            "remote: Compressing objects: 100% (950/950), done.        ",
            "remote: Enumerating objects: 11818, done.        ",
            "Cloning into 'storefront'...",
            "remote: Total 11818 (delta 2155), reused 2001 (delta 1985), pack-reused 8883 (from 2)        ",
            "",
        ] {
            assert_eq!(parse_progress(line), None, "{line}");
        }
    }

    #[test]
    fn reads_the_repository_of_a_github_remote() {
        for url in [
            "https://github.com/acme/storefront.git",
            "https://github.com/acme/storefront",
            "git@github.com:acme/storefront.git",
            "ssh://git@github.com/acme/storefront.git",
            "https://x-access-token@github.com/acme/storefront/",
        ] {
            assert_eq!(
                origin_repo(url).as_deref(),
                Some("acme/storefront"),
                "{url}"
            );
        }
        for url in [
            "https://gitlab.com/acme/storefront.git",
            "/Users/alex/repos/storefront.git",
            "git@github.com:acme",
        ] {
            assert_eq!(origin_repo(url), None, "{url}");
        }
    }

    fn sh(dir: &Path, script: &str) {
        let out = std::process::Command::new("sh")
            .arg("-c")
            .arg(script)
            .current_dir(dir)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{script}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    #[test]
    fn refuses_a_folder_that_is_not_one_name_under_a_full_path() {
        assert_eq!(
            clone_dest("/srv/code", "storefront").unwrap(),
            PathBuf::from("/srv/code/storefront")
        );
        assert_eq!(
            clone_dest("~/moonlet", "storefront").unwrap(),
            dirs::home_dir().unwrap().join("moonlet/storefront")
        );
        for (parent, name, error) in [
            (
                "code",
                "storefront",
                "Clone into needs a full path, like ~/moonlet",
            ),
            (
                "",
                "storefront",
                "Clone into needs a full path, like ~/moonlet",
            ),
            ("/srv/code", "", "The folder name cannot be empty"),
            ("/srv/code", "a/b", "The folder name cannot hold /"),
            ("/srv/code", "..", "The folder name cannot be . or .."),
        ] {
            assert_eq!(
                clone_dest(parent, name).unwrap_err().to_string(),
                error,
                "{parent} {name}"
            );
        }
    }

    #[tokio::test]
    async fn tells_a_free_folder_a_clone_of_the_repository_and_another_folder_apart() {
        let tmp = tempfile::tempdir().unwrap();
        let parent = tmp.path().to_str().unwrap();
        let free = clone_target("acme/storefront", parent, "storefront")
            .await
            .unwrap();
        assert_eq!(
            free,
            CloneTarget {
                path: format!("{parent}/storefront"),
                exists: false,
                same_repo: false,
                branch: None,
                free_name: "storefront".into()
            }
        );

        sh(
            tmp.path(),
            "git init -q -b trunk storefront && git -C storefront remote add origin git@github.com:acme/storefront.git && mkdir storefront-2",
        );
        let clone = clone_target("acme/storefront", parent, "storefront")
            .await
            .unwrap();
        assert_eq!(
            clone,
            CloneTarget {
                path: format!("{parent}/storefront"),
                exists: true,
                same_repo: true,
                branch: Some("trunk".into()),
                free_name: "storefront-3".into()
            }
        );

        let other = clone_target("acme/payments-api", parent, "storefront")
            .await
            .unwrap();
        assert!(other.exists && !other.same_repo, "{other:?}");
        let plain = clone_target("acme/storefront", parent, "storefront-2")
            .await
            .unwrap();
        assert_eq!(
            plain,
            CloneTarget {
                path: format!("{parent}/storefront-2"),
                exists: true,
                same_repo: false,
                branch: None,
                free_name: "storefront-2-2".into()
            }
        );
    }

    #[test]
    fn says_why_a_clone_failed_in_gits_words() {
        // `git clone --progress` of a repository that does not exist.
        let missing = "Cloning into 'nf'...\nremote: Repository not found.\nfatal: repository 'https://github.com/acme/nope.git/' not found\n";
        assert_eq!(
            failure_reason(missing),
            "repository 'https://github.com/acme/nope.git/' not found"
        );
        // `gh repo view` of a repository that does not exist.
        let gh =
            "GraphQL: Could not resolve to a Repository with the name 'acme/nope'. (repository)\n";
        assert_eq!(
            failure_reason(gh),
            "GraphQL: Could not resolve to a Repository with the name 'acme/nope'. (repository)"
        );
        assert_eq!(failure_reason(""), "it ended without saying why");
    }

    #[test]
    fn clones_with_gh_when_signed_in_else_with_git() {
        let dest = "/Users/alex/moonlet/storefront";
        let args = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(
            clone_command("acme/storefront", None, true, dest),
            (
                "gh",
                args(&["repo", "clone", "acme/storefront", dest, "--", "--progress"])
            )
        );
        assert_eq!(
            clone_command("acme/storefront", None, false, dest),
            (
                "git",
                args(&[
                    "clone",
                    "--progress",
                    "https://github.com/acme/storefront.git",
                    dest
                ])
            )
        );
        // A typed SSH address is used as it is, signed in or not.
        for signed_in in [true, false] {
            assert_eq!(
                clone_command(
                    "acme/storefront",
                    Some("git@github.com:acme/storefront.git"),
                    signed_in,
                    dest
                ),
                (
                    "git",
                    args(&[
                        "clone",
                        "--progress",
                        "git@github.com:acme/storefront.git",
                        dest
                    ])
                )
            );
        }
    }

    #[tokio::test]
    async fn a_folder_is_the_same_project_by_its_identity() {
        let tmp = tempfile::tempdir().unwrap();
        let parent = tmp.path().to_str().unwrap();
        sh(
            tmp.path(),
            "git init -q -b main ledger && git -C ledger -c user.name=t -c user.email=t@t commit -q --allow-empty -m ledger && git -C ledger remote add origin git@gitlab.com:acme/ledger.git",
        );
        let root = git::git_text(&tmp.path().join("ledger"), &["rev-list", "--max-parents=0", "HEAD"])
            .await
            .unwrap();
        let want = |origin: &str, root: &str| ProjectIdentity {
            origin: Some(origin.into()),
            root: Some(root.into()),
        };
        let same = origin_clone_target(&want("gitlab.com/acme/ledger", &root), parent, "ledger")
            .await
            .unwrap();
        assert_eq!(
            same,
            CloneTarget {
                path: format!("{parent}/ledger"),
                exists: true,
                same_repo: true,
                branch: Some("main".into()),
                free_name: "ledger-2".into()
            }
        );
        let other_root = "4171b03ff0d2bd434751f17bc9d34da784f97e72";
        let other = origin_clone_target(&want("gitlab.com/acme/ledger", other_root), parent, "ledger")
            .await
            .unwrap();
        assert!(other.exists && !other.same_repo, "{other:?}");
    }

    #[test]
    fn accepts_only_an_origin_as_a_project_identity_holds_it() {
        let parts = |o: &str| {
            let o = Origin::parse(o).unwrap();
            (o.host.to_string(), o.port.map(String::from), o.path.to_string())
        };
        let owned = |h: &str, p: Option<&str>, path: &str| (h.to_string(), p.map(String::from), path.to_string());
        assert_eq!(parts("github.com/acme/shop"), owned("github.com", None, "acme/shop"));
        assert_eq!(parts("gitlab.com/group/sub/shop"), owned("gitlab.com", None, "group/sub/shop"));
        assert_eq!(parts("git.example.com:2222/acme/shop"), owned("git.example.com", Some("2222"), "acme/shop"));
        assert_eq!(parts("codeberg.org/acme/shop.js"), owned("codeberg.org", None, "acme/shop.js"));
        // An ssh host alias, and an IPv6 address, as normalize_origin keeps them.
        assert_eq!(parts("gh_work/acme/shop"), owned("gh_work", None, "acme/shop"));
        assert_eq!(parts("[fe80::1]:2222/acme/shop"), owned("[fe80::1]", Some("2222"), "acme/shop"));
        for bad in [
            "-oProxyCommand=x/a",
            "github.com/../etc",
            "github.com/acme/-shop",
            "github.com//shop",
            "example.com/a b",
            "github.com",
            "github.com/",
            "github.com:22x/acme/shop",
            "github.com/acme/./shop",
            "user@github.com/acme/shop",
            "[fe80::1/acme/shop",
            "[x]/acme/shop",
            "[::1]x/acme/shop",
            "",
        ] {
            assert_eq!(
                Origin::parse(bad).unwrap_err().to_string(),
                format!("not a project origin: {bad}"),
                "{bad}"
            );
        }
    }

    #[test]
    fn accepts_only_a_commit_id_as_a_root() {
        let sha1 = "41f5b5f0a1c2d3e4f5a6b7c8d9e0f1a2b3c4d5e6";
        let sha256 = "a".repeat(64);
        assert_eq!(checked_root(sha1).unwrap(), sha1);
        assert_eq!(checked_root(&sha256).unwrap(), sha256);
        // git prints lowercase; an uppercase root would never match a clone.
        let upper = sha1.to_uppercase();
        for bad in ["41f5b5f", "--all", &"g".repeat(40), upper.as_str(), ""] {
            assert_eq!(
                checked_root(bad).unwrap_err().to_string(),
                format!("not a root commit: {bad}"),
                "{bad}"
            );
        }
    }

    #[test]
    fn tries_ssh_then_https_and_https_first_on_github() {
        let urls = |o: &str| Origin::parse(o).unwrap().urls();
        assert_eq!(
            urls("gitlab.com/acme/ledger"),
            [
                "git@gitlab.com:acme/ledger.git",
                "https://gitlab.com/acme/ledger.git"
            ]
        );
        // The port may be SSH's or HTTPS's: HTTPS is tried without it too.
        assert_eq!(
            urls("git.example.com:2222/acme/shop"),
            [
                "ssh://git@git.example.com:2222/acme/shop.git",
                "https://git.example.com:2222/acme/shop.git",
                "https://git.example.com/acme/shop.git"
            ]
        );
        assert_eq!(
            urls("github.com/acme/shop"),
            [
                "https://github.com/acme/shop.git",
                "git@github.com:acme/shop.git"
            ]
        );
        assert_eq!(
            urls("[fe80::1]/acme/shop"),
            [
                "ssh://git@[fe80::1]/acme/shop.git",
                "https://[fe80::1]/acme/shop.git"
            ]
        );
    }

    #[test]
    fn a_github_origin_of_owner_and_name_can_go_through_gh() {
        let gh = |o: &str| Origin::parse(o).unwrap().github_repo().map(String::from);
        assert_eq!(gh("github.com/acme/shop").as_deref(), Some("acme/shop"));
        assert_eq!(gh("github.com/acme/shop/wiki"), None);
        assert_eq!(gh("github.com:8443/acme/shop"), None);
        assert_eq!(gh("gitlab.com/acme/shop"), None);
        assert_eq!(Origin::parse("gitlab.com/group/sub/ledger").unwrap().name(), "ledger");
    }

    #[test]
    fn says_why_an_address_could_not_be_reached() {
        assert_eq!(
            reach_reason(&fixture("git-ls-remote-ssh-denied.txt")),
            "git@gitlab.com: Permission denied (publickey)."
        );
        assert_eq!(
            reach_reason(&fixture("git-ls-remote-ssh-unresolved.txt")),
            "ssh: Could not resolve hostname git.example.com: nodename nor servname provided, or not known"
        );
        assert_eq!(
            reach_reason(&fixture("git-ls-remote-https-no-credentials.txt")),
            "could not read Username for 'https://gitlab.com': terminal prompts disabled"
        );
    }

    #[test]
    fn clones_an_origin_only_from_one_of_its_addresses() {
        let dest = "/Users/sam/moonlet/ledger";
        let args = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(
            origin_clone_command(
                "gitlab.com/acme/ledger",
                Some("git@gitlab.com:acme/ledger.git"),
                dest
            )
            .unwrap(),
            (
                "git",
                args(&[
                    "clone",
                    "--progress",
                    "git@gitlab.com:acme/ledger.git",
                    dest
                ])
            )
        );
        assert_eq!(
            origin_clone_command("github.com/acme/shop", None, dest).unwrap(),
            (
                "gh",
                args(&["repo", "clone", "acme/shop", dest, "--", "--progress"])
            )
        );
        assert_eq!(
            origin_clone_command(
                "gitlab.com/acme/ledger",
                Some("ext::sh -c touch% /tmp/x"),
                dest
            )
            .unwrap_err()
            .to_string(),
            "ext::sh -c touch% /tmp/x is not an address of gitlab.com/acme/ledger"
        );
        assert_eq!(
            origin_clone_command("gitlab.com/acme/ledger", None, dest)
                .unwrap_err()
                .to_string(),
            "gitlab.com/acme/ledger is not on GitHub: pick one of its addresses"
        );
    }

    /// Runs a fake clone program (a shell script) with `silence`; the
    /// progress it reported, and how it ended. A clone that is never
    /// stopped fails the test instead of hanging it.
    async fn watched(script: &str, silence: Duration) -> (Vec<Progress>, Result<()>) {
        let tmp = tempfile::tempdir().unwrap();
        let dest = tmp.path().join("clone");
        let mut seen = Vec::new();
        let ended = tokio::time::timeout(
            Duration::from_secs(10),
            run_clone_watched(
                "sh",
                vec!["-c".into(), script.into()],
                &[],
                &dest,
                silence,
                |p| seen.push(p),
            ),
        )
        .await
        .expect("the clone was never stopped");
        (seen, ended)
    }

    const STOPPED: &str = "The clone stopped: nothing came from the server for 2 minutes. Check the network or your access to the repository, and try again.";

    #[tokio::test]
    async fn a_clone_that_keeps_reporting_goes_on_past_the_silence() {
        // 15 reports 0.2 s apart: 3 s in all, with at most 0.2 s of silence.
        let script = "i=1; while [ $i -le 15 ]; do printf 'Receiving objects: %3d%% (%d/15)\\r' $((i*100/15)) $i >&2; sleep 0.2; i=$((i+1)); done";
        let (seen, ended) = watched(script, Duration::from_secs(1)).await;
        ended.unwrap();
        assert_eq!(seen.len(), 15);
        assert_eq!(seen.last().map(|p| (p.current, p.total)), Some((15, 15)));
    }

    #[tokio::test]
    async fn any_output_starts_the_silence_again_though_it_is_no_progress() {
        let script = "i=0; while [ $i -lt 15 ]; do printf 'remote: Total 0 (delta 0)\\r' >&2; sleep 0.2; i=$((i+1)); done";
        let (seen, ended) = watched(script, Duration::from_secs(1)).await;
        ended.unwrap();
        assert_eq!(seen, []);
    }

    #[tokio::test]
    async fn a_clone_that_goes_silent_is_stopped_with_everything_it_started() {
        let tmp = tempfile::tempdir().unwrap();
        let pid_file = tmp.path().join("child.pid");
        let script = format!(
            "sleep 30 & echo $! > '{}'; echo \"Cloning into 'x'...\" >&2; sleep 30",
            pid_file.display()
        );
        let began = std::time::Instant::now();
        let (_, ended) = watched(&script, Duration::from_secs(1)).await;
        assert_eq!(ended.unwrap_err().to_string(), STOPPED);
        assert!(began.elapsed() < Duration::from_secs(5), "{:?}", began.elapsed());
        let pid = std::fs::read_to_string(&pid_file).unwrap();
        let alive = || {
            std::process::Command::new("kill")
                .args(["-0", pid.trim()])
                .stderr(Stdio::null())
                .status()
                .unwrap()
                .success()
        };
        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        while alive() && std::time::Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert!(!alive(), "the clone's child {pid} is still running");
    }

    #[tokio::test]
    async fn a_clone_that_prints_nothing_is_stopped() {
        let (_, ended) = watched("sleep 30", Duration::from_secs(1)).await;
        assert_eq!(ended.unwrap_err().to_string(), STOPPED);
    }

    /// Kills the `sleep` a fake clone left behind, whose pid is in `file`.
    fn kill_left_behind(file: &Path) {
        if let Ok(pid) = std::fs::read_to_string(file) {
            let _ = std::process::Command::new("kill").arg(pid.trim()).status();
        }
    }

    #[tokio::test]
    async fn a_clone_that_exited_does_not_wait_for_a_process_it_left_holding_stderr() {
        let tmp = tempfile::tempdir().unwrap();
        let pid_file = tmp.path().join("left.pid");
        let script = format!("sleep 30 & echo $! > '{}'; exit 0", pid_file.display());
        let began = std::time::Instant::now();
        let (_, ended) = watched(&script, Duration::from_secs(1)).await;
        kill_left_behind(&pid_file);
        ended.unwrap();
        assert!(began.elapsed() < Duration::from_secs(5), "{:?}", began.elapsed());
    }

    #[tokio::test]
    async fn a_clone_that_failed_says_why_though_it_left_a_process_holding_stderr() {
        let tmp = tempfile::tempdir().unwrap();
        let pid_file = tmp.path().join("left.pid");
        let script = format!(
            "sleep 30 & echo $! > '{}'; echo 'fatal: repository not found' >&2; exit 128",
            pid_file.display()
        );
        let began = std::time::Instant::now();
        let (_, ended) = watched(&script, Duration::from_secs(1)).await;
        kill_left_behind(&pid_file);
        assert_eq!(ended.unwrap_err().to_string(), "repository not found");
        assert!(began.elapsed() < Duration::from_secs(5), "{:?}", began.elapsed());
    }
}
