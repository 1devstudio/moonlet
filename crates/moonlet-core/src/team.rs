//! This host's teammates (X127), kept in `team.json` beside `state.json`:
//! long-lived agents of a workspace that answer in one chat and get work
//! done by starting sessions in the projects they may work in.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use crate::design::agent::Launch;
use anyhow::{Result, bail};
use moonlet_proto::methods::{TeamHire, TeamUpdate};
use moonlet_proto::types::{Teammate, WorkspaceColor};
use serde::{Deserialize, Serialize};

#[derive(Debug, Default, Serialize, Deserialize)]
struct Saved {
    #[serde(default)]
    teammates: Vec<Teammate>,
}

pub struct Team {
    file: PathBuf,
    saved: Mutex<Saved>,
}

impl Team {
    /// An unreadable file starts the team empty.
    pub fn load(file: PathBuf) -> Self {
        let saved = std::fs::read(&file)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        Team {
            file,
            saved: Mutex::new(saved),
        }
    }

    /// Every teammate, in the order hired.
    pub fn list(&self) -> Vec<Teammate> {
        self.saved.lock().unwrap().teammates.clone()
    }

    pub fn get(&self, id: &str) -> Option<Teammate> {
        self.list().into_iter().find(|t| t.id == id)
    }

    /// Hires a teammate as `id`. The caller has checked that the workspace
    /// and the projects exist.
    pub fn hire(&self, req: TeamHire, id: String, now: u64) -> Result<Teammate> {
        let mut saved = self.saved.lock().unwrap();
        let name = free_name(&saved.teammates, &req.workspace, &req.name, None)?;
        let role = req.role.trim();
        if role.is_empty() {
            bail!("the role is empty");
        }
        let teammate = Teammate {
            id,
            workspace: req.workspace,
            name,
            role: role.to_string(),
            instructions: req.instructions.trim().to_string(),
            color: req.color.unwrap_or(WorkspaceColor::Clay),
            model: req.model,
            effort: req.effort,
            mode: req.mode,
            all_projects: req.all_projects.unwrap_or(req.project_ids.is_empty()),
            project_ids: req.project_ids,
            paused: false,
            chat: None,
            hired_at: now,
        };
        saved.teammates.push(teammate.clone());
        self.save(&saved)?;
        Ok(teammate)
    }

    /// Changes what `req` gives.
    pub fn update(&self, req: TeamUpdate) -> Result<Teammate> {
        let mut saved = self.saved.lock().unwrap();
        let at = position(&saved.teammates, &req.id)?;
        let mut t = saved.teammates[at].clone();
        if let Some(name) = &req.name {
            t.name = free_name(&saved.teammates, &t.workspace, name, Some(&t.id))?;
        }
        if let Some(role) = &req.role {
            if role.trim().is_empty() {
                bail!("the role is empty");
            }
            t.role = role.trim().to_string();
        }
        if let Some(text) = &req.instructions {
            t.instructions = text.trim().to_string();
        }
        if let Some(color) = req.color {
            t.color = color;
        }
        if req.model.is_some() {
            t.model = req.model;
        }
        if req.effort.is_some() {
            t.effort = req.effort;
        }
        if req.mode.is_some() {
            t.mode = req.mode;
        }
        if let Some(ids) = req.project_ids {
            t.project_ids = ids;
        }
        if let Some(all) = req.all_projects {
            t.all_projects = all;
        }
        if let Some(paused) = req.paused {
            t.paused = paused;
        }
        saved.teammates[at] = t.clone();
        self.save(&saved)?;
        Ok(t)
    }

    /// Records the teammate's chat, or that it has none any more.
    pub fn set_chat(&self, id: &str, chat: Option<u32>) -> Result<Teammate> {
        let mut saved = self.saved.lock().unwrap();
        let at = position(&saved.teammates, id)?;
        saved.teammates[at].chat = chat;
        let t = saved.teammates[at].clone();
        self.save(&saved)?;
        Ok(t)
    }

    pub fn let_go(&self, id: &str) -> Result<Teammate> {
        let mut saved = self.saved.lock().unwrap();
        let at = position(&saved.teammates, id)?;
        let t = saved.teammates.remove(at);
        self.save(&saved)?;
        Ok(t)
    }

    /// Lets go of every teammate of a workspace that is gone, and returns
    /// them.
    pub fn keep_workspaces(&self, live: &[String]) -> Result<Vec<Teammate>> {
        let mut saved = self.saved.lock().unwrap();
        let (kept, gone): (Vec<_>, Vec<_>) = std::mem::take(&mut saved.teammates)
            .into_iter()
            .partition(|t| live.contains(&t.workspace));
        saved.teammates = kept;
        if !gone.is_empty() {
            self.save(&saved)?;
        }
        Ok(gone)
    }

    fn save(&self, saved: &Saved) -> Result<()> {
        if let Some(dir) = self.file.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = self.file.with_extension("json.tmp");
        crate::paths::write_whole(&self.file, &tmp, &serde_json::to_vec_pretty(saved)?, 0o600)?;
        Ok(())
    }
}

fn position(teammates: &[Teammate], id: &str) -> Result<usize> {
    match teammates.iter().position(|t| t.id == id) {
        Some(at) => Ok(at),
        None => bail!("no teammate {id}"),
    }
}

/// `name` trimmed, when no other teammate of the workspace has it.
fn free_name(
    teammates: &[Teammate],
    workspace: &str,
    name: &str,
    own: Option<&str>,
) -> Result<String> {
    let name = name.trim();
    if name.is_empty() {
        bail!("the name is empty");
    }
    let taken = teammates.iter().any(|t| {
        t.workspace == workspace
            && Some(t.id.as_str()) != own
            && t.name.to_lowercase() == name.to_lowercase()
    });
    if taken {
        bail!("{name} is already on the team");
    }
    Ok(name.to_string())
}

/// Whether the teammate may start a session in `project`; `held` says
/// whether the teammate's workspace holds that project.
pub fn may_work_in(t: &Teammate, project: &str, held: bool) -> bool {
    held && (t.all_projects || t.project_ids.iter().any(|p| p == project))
}

/// The launch of a teammate's chat in its folder `dir`. `projects` are the
/// names of the projects it may work in, and `bin` the real path of the
/// `moonlet` binary: a command naming it another way is never allowed by a
/// rule.
pub fn chat_launch(t: &Teammate, projects: &[String], dir: &Path, bin: &Path) -> Launch {
    let bin = bin.display();
    let settings = serde_json::json!({
        "permissions": {
            "allow": [format!("Bash({bin} session:*)"), format!("Bash({bin} project:*)")],
            "deny": ["Edit", "Write", "NotebookEdit"],
        }
    });
    let mut prompt = format!(
        "You are {}, {} on this moonlet workspace's team.\n\n",
        t.name, t.role
    );
    if !t.instructions.is_empty() {
        prompt.push_str(&format!(
            "Your standing instructions:\n{}\n\n",
            t.instructions
        ));
    }
    prompt.push_str(&format!(
        "You never edit code yourself. You get work done by starting sessions and following them, \
         with the moonlet command at `{bin}`, always run by that path:\n\
         - `project ls` lists the projects you may work in.\n\
         - `session new <project> <prompt>` starts a session whose agent does the work.\n\
         - `session ls` lists the sessions, `session wait <id>` waits for one, \
         `session read <id>` prints its agent's last reply, and `session send <id> <text>` answers it.\n\n\
         Projects you may work in: {}.\n\n\
         Say hello in one line, then wait for the first request.",
        if projects.is_empty() {
            "none yet".to_string()
        } else {
            projects.join(", ")
        },
    ));
    Launch {
        cwd: dir.display().to_string(),
        add_dirs: vec![],
        settings: settings.to_string(),
        title: t.name.clone(),
        mode: t.mode.clone().unwrap_or_default(),
        prompt,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn team() -> (tempfile::TempDir, Team) {
        let dir = tempfile::tempdir().unwrap();
        let team = Team::load(dir.path().join("team.json"));
        (dir, team)
    }

    fn mira() -> TeamHire {
        TeamHire {
            workspace: "w1".into(),
            name: "Mira".into(),
            role: "Staff manager".into(),
            ..Default::default()
        }
    }

    #[test]
    fn a_hired_teammate_is_listed() {
        let (_dir, team) = team();
        let t = team.hire(mira(), "t1".into(), 1_000).unwrap();
        assert_eq!(t.id, "t1");
        assert_eq!(t.name, "Mira");
        assert_eq!(t.role, "Staff manager");
        assert_eq!(t.workspace, "w1");
        assert_eq!(t.hired_at, 1_000);
        assert!(t.all_projects);
        assert!(!t.paused);
        assert_eq!(team.list(), vec![t]);
    }

    fn refusal<T: std::fmt::Debug>(r: Result<T>) -> String {
        r.unwrap_err().to_string()
    }

    #[test]
    fn an_empty_or_taken_name_is_refused() {
        let (_dir, team) = team();
        team.hire(mira(), "t1".into(), 1).unwrap();
        let blank = TeamHire {
            name: "  ".into(),
            ..mira()
        };
        assert_eq!(
            refusal(team.hire(blank, "t2".into(), 2)),
            "the name is empty"
        );
        let again = TeamHire {
            name: " mira ".into(),
            ..mira()
        };
        assert_eq!(
            refusal(team.hire(again, "t2".into(), 2)),
            "mira is already on the team"
        );
        let no_role = TeamHire {
            name: "Otto".into(),
            role: " ".into(),
            ..mira()
        };
        assert_eq!(
            refusal(team.hire(no_role, "t2".into(), 2)),
            "the role is empty"
        );
        // Another workspace may have its own Mira.
        let other = TeamHire {
            workspace: "w2".into(),
            ..mira()
        };
        assert_eq!(team.hire(other, "t3".into(), 3).unwrap().name, "Mira");
    }

    #[test]
    fn naming_projects_limits_the_teammate_to_them() {
        let (_dir, team) = team();
        let req = TeamHire {
            project_ids: vec!["p1".into()],
            ..mira()
        };
        let t = team.hire(req, "t1".into(), 1).unwrap();
        assert!(!t.all_projects);
        assert!(may_work_in(&t, "p1", true));
        assert!(!may_work_in(&t, "p2", true));
        let all = team
            .update(TeamUpdate {
                id: "t1".into(),
                all_projects: Some(true),
                ..Default::default()
            })
            .unwrap();
        assert!(may_work_in(&all, "p2", true));
        assert!(!may_work_in(&all, "p9", false));
    }

    #[test]
    fn an_update_changes_only_what_it_gives() {
        let (_dir, team) = team();
        team.hire(mira(), "t1".into(), 1).unwrap();
        let t = team
            .update(TeamUpdate {
                id: "t1".into(),
                role: Some("CTO".into()),
                instructions: Some("Keep the board tidy.".into()),
                paused: Some(true),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(t.name, "Mira");
        assert_eq!(t.role, "CTO");
        assert_eq!(t.instructions, "Keep the board tidy.");
        assert!(t.paused);
        assert_eq!(team.get("t1"), Some(t));
        let gone = TeamUpdate {
            id: "nope".into(),
            ..Default::default()
        };
        assert_eq!(refusal(team.update(gone)), "no teammate nope");
    }

    #[test]
    fn a_teammate_let_go_is_no_longer_listed() {
        let (_dir, team) = team();
        team.hire(mira(), "t1".into(), 1).unwrap();
        team.hire(
            TeamHire {
                name: "Otto".into(),
                ..mira()
            },
            "t2".into(),
            2,
        )
        .unwrap();
        team.let_go("t1").unwrap();
        let names: Vec<String> = team.list().into_iter().map(|t| t.name).collect();
        assert_eq!(names, ["Otto"]);
        assert_eq!(refusal(team.let_go("t1")), "no teammate t1");
    }

    #[test]
    fn teammates_are_read_back_from_the_file() {
        let (dir, team) = team();
        team.hire(mira(), "t1".into(), 1).unwrap();
        team.set_chat("t1", Some(7)).unwrap();
        let again = Team::load(dir.path().join("team.json"));
        let t = again.get("t1").unwrap();
        assert_eq!((t.name.as_str(), t.chat), ("Mira", Some(7)));
    }

    #[test]
    fn a_workspace_that_is_gone_takes_its_teammates() {
        let (_dir, team) = team();
        team.hire(mira(), "t1".into(), 1).unwrap();
        team.hire(
            TeamHire {
                workspace: "w2".into(),
                name: "Otto".into(),
                ..mira()
            },
            "t2".into(),
            2,
        )
        .unwrap();
        let gone = team.keep_workspaces(&["w2".to_string()]).unwrap();
        assert_eq!(gone.len(), 1);
        assert_eq!(gone[0].name, "Mira");
        assert_eq!(team.list().len(), 1);
    }

    #[test]
    fn a_teammates_chat_starts_with_who_it_is_and_what_it_may_do() {
        let (_dir, team) = team();
        let req = TeamHire {
            instructions: "Keep the board tidy.".into(),
            ..mira()
        };
        let t = team.hire(req, "t1".into(), 1).unwrap();
        let launch = chat_launch(
            &t,
            &["storefront".to_string(), "api".to_string()],
            Path::new("/home/team/t1"),
            Path::new("/opt/moonlet"),
        );
        assert_eq!(launch.cwd, "/home/team/t1");
        assert_eq!(launch.title, "Mira");
        assert_eq!(launch.mode, "");
        assert!(launch.prompt.starts_with(
            "You are Mira, Staff manager on this moonlet workspace's team.\n\nYour standing instructions:\nKeep the board tidy.\n\n"
        ), "{}", launch.prompt);
        assert!(
            launch
                .prompt
                .contains("Projects you may work in: storefront, api."),
            "{}",
            launch.prompt
        );
        assert!(
            launch.prompt.contains(
                "with the moonlet command at `/opt/moonlet`, always run by that path:\n- `project ls` lists the projects you may work in.\n- `session new <project> <prompt>` starts"
            ),
            "{}",
            launch.prompt
        );
        assert_eq!(
            launch.settings,
            r#"{"permissions":{"allow":["Bash(/opt/moonlet session:*)","Bash(/opt/moonlet project:*)"],"deny":["Edit","Write","NotebookEdit"]}}"#
        );
    }
}
