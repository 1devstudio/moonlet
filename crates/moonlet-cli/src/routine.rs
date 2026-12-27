//! `moonlet team routine …` (X148): what an agent's flags make of a
//! teammate's routine, and how routines are printed.

use anyhow::{Result, bail};
use moonlet_core::routines::when_text;
use moonlet_proto::methods::TeammateRoutines;
use moonlet_proto::types::{Routine, RoutineWhen};
use serde_json::Value;

use crate::task;

#[derive(clap::Subcommand)]
pub enum RoutineAction {
    /// List a teammate's routines, or every teammate's.
    Ls {
        teammate: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Add a routine: a name, what to do, and one of --at, --board with
    /// --column, or --pr.
    Add {
        teammate: String,
        #[arg(long)]
        name: String,
        /// What the teammate does at each run. It gets only this text.
        #[arg(long = "do", allow_hyphen_values = true)]
        text: String,
        #[command(flatten)]
        when: WhenArgs,
        /// Add it switched off.
        #[arg(long)]
        off: bool,
    },
    /// Change a routine, by its name or id: only what is given.
    Set {
        teammate: String,
        routine: String,
        #[arg(long)]
        name: Option<String>,
        /// What the teammate does at each run, as a whole.
        #[arg(long = "do", allow_hyphen_values = true)]
        text: Option<String>,
        #[command(flatten)]
        when: WhenArgs,
        /// Every day of the week.
        #[arg(long, conflicts_with = "working_days")]
        every_day: bool,
        #[arg(long, conflicts_with = "off")]
        on: bool,
        #[arg(long)]
        off: bool,
    },
    /// Delete a routine, by its name or id.
    Rm { teammate: String, routine: String },
}

/// When a routine runs.
#[derive(clap::Args, Default)]
pub struct WhenArgs {
    /// Every day at a time of day, such as 9:00.
    #[arg(long)]
    at: Option<String>,
    /// When a task lands in --column of this board.
    #[arg(long)]
    board: Option<String>,
    #[arg(long)]
    column: Option<String>,
    /// When the pull request of a session it started is ready, or merged.
    #[arg(long, value_parser = ["ready", "merged"])]
    pr: Option<String>,
    /// Only Monday to Friday.
    #[arg(long)]
    working_days: bool,
}

impl WhenArgs {
    /// The one trigger given, or none.
    fn trigger(&self) -> Result<Option<RoutineWhen>> {
        let task = match (&self.board, &self.column) {
            (Some(board), Some(column)) => Some(RoutineWhen::Task { board: board.clone(), column: column.clone() }),
            (None, None) => None,
            _ => bail!("give --board and --column together"),
        };
        let mut given = [
            self.at.clone().map(|at| RoutineWhen::Schedule { at }),
            task,
            self.pr.as_ref().map(|pr| RoutineWhen::Session { change: format!("pr_{pr}") }),
        ]
        .into_iter()
        .flatten();
        let first = given.next();
        if given.next().is_some() {
            bail!("a routine runs on one thing: --at, --board with --column, or --pr");
        }
        Ok(first)
    }
}

/// The routine `action` adds or changes, among `of`'s. For `set` it is the
/// whole routine as it becomes, by its id.
pub fn made(action: &RoutineAction, of: &TeammateRoutines) -> Result<Routine> {
    match action {
        RoutineAction::Add { name, text, when, off, .. } => {
            let Some(trigger) = when.trigger()? else {
                bail!("say when it runs: --at 9:00, --board <name> --column <name>, or --pr ready|merged");
            };
            if let Some(r) = of.routines.iter().find(|r| r.name.to_lowercase() == name.trim().to_lowercase()) {
                bail!("{} already has a routine {}; change it with `team routine set`", of.teammate, r.name);
            }
            Ok(Routine { id: String::new(), name: name.trim().into(), on: !off, when: trigger, text: text.clone(), working_days: when.working_days, since: 0, last_ran: None })
        }
        RoutineAction::Set { routine, name, text, when, every_day, on, off, .. } => {
            let mut r = find(of, routine)?.clone();
            let trigger = when.trigger()?;
            if name.is_none() && text.is_none() && trigger.is_none() && !(when.working_days || *every_day || *on || *off) {
                bail!("nothing to change: give --name, --do, when it runs, --on or --off");
            }
            r.name = name.clone().map_or(r.name, |n| n.trim().to_string());
            r.text = text.clone().unwrap_or(r.text);
            r.when = trigger.unwrap_or(r.when);
            r.working_days = (r.working_days || when.working_days) && !every_day;
            r.on = (r.on || *on) && !off;
            Ok(r)
        }
        _ => bail!("it makes no routine"),
    }
}

/// The routine of `of` called `named`, by its id or its name in any case.
pub fn find<'a>(of: &'a TeammateRoutines, named: &str) -> Result<&'a Routine> {
    let listed = |rs: &[&Routine]| rs.iter().map(|r| format!("{} ({})", r.name, r.id)).collect::<Vec<_>>().join(", ");
    if let Some(r) = of.routines.iter().find(|r| r.id == named) {
        return Ok(r);
    }
    let same: Vec<&Routine> = of.routines.iter().filter(|r| r.name.to_lowercase() == named.trim().to_lowercase()).collect();
    match same[..] {
        [r] => Ok(r),
        [] if of.routines.is_empty() => bail!("{} has no routines", of.teammate),
        [] => bail!("{} has no routine {named}; the routines: {}", of.teammate, listed(&of.routines.iter().collect::<Vec<_>>())),
        _ => bail!("{} has more than one routine {named}; name it by its id: {}", of.teammate, listed(&same)),
    }
}

/// `r` with its board and column written as the shared boards of
/// `snapshot` write them; refused when they have none such. A board whose
/// columns are not known yet leaves the column as given, with a note.
pub fn on_a_board(mut r: Routine, snapshot: &Value) -> Result<(Routine, Option<String>)> {
    let mut note = None;
    if let RoutineWhen::Task { board, column } = &mut r.when {
        let (id, name) = task::board(snapshot, board)?;
        // The daemon matches a board by its name, which two may share.
        let ids = task::ids_named(snapshot, &name);
        if let Some(c) = ids.iter().find_map(|id| task::column(snapshot, id, column).ok()) {
            *column = c;
        } else if ids.iter().all(|id| task::has_columns(snapshot, id)) {
            task::column(snapshot, &id, column)?;
        } else {
            note = Some(format!("moonlet does not know the columns of {name} yet, so the column is not checked."));
        }
        *board = name;
    }
    Ok((r, note))
}

/// "every working day at 9:00", with "off" when it is.
pub fn runs(r: &Routine) -> String {
    format!("{}{}", when_text(r), if r.on { "" } else { ", off" })
}

/// Routines as `team routine ls` prints them. `ago` says how long ago a time was.
pub fn lines(all: &[TeammateRoutines], ago: impl Fn(u64) -> String) -> String {
    let mut out = String::new();
    for of in all {
        if of.routines.is_empty() {
            out.push_str(&format!("{} has no routines.\n", of.teammate));
            continue;
        }
        out.push_str(&format!("{}\n", of.teammate));
        for r in &of.routines {
            let ran = r.last_ran.map_or("never ran".to_string(), |at| format!("last ran {}", ago(at)));
            out.push_str(&format!("  {}  {}: {}, {ran}\n", r.id, r.name, runs(r)));
            for line in r.text.lines() {
                out.push_str(format!("      {line}").trim_end());
                out.push('\n');
            }
        }
    }
    out
}

/// How long `ms` is, in its largest unit.
pub fn ago(ms: u64) -> String {
    match ms / 60_000 {
        0 => "just now".into(),
        m @ 1..60 => format!("{m} min ago"),
        m @ 60..1440 => format!("{} h ago", m / 60),
        m => format!("{} d ago", m / 1440),
    }
}

#[cfg(test)]
mod tests {
    use clap::Parser;

    use super::*;
    use crate::{Cli, Cmd, TeamAction};

    /// The words of a shell line: split at spaces, with quotes taken off.
    fn words(line: &str) -> Vec<String> {
        let (mut out, mut word, mut quote, mut any) = (Vec::new(), String::new(), None, false);
        for c in line.chars() {
            match (quote, c) {
                (Some(q), _) if c == q => quote = None,
                (Some(_), _) => word.push(c),
                (None, '"' | '\'') => (quote, any) = (Some(c), true),
                (None, '#') if word.is_empty() && !any => break,
                (None, ' ') => {
                    if any || !word.is_empty() {
                        out.push(std::mem::take(&mut word));
                    }
                    any = false;
                }
                (None, _) => word.push(c),
            }
        }
        if any || !word.is_empty() {
            out.push(word);
        }
        out
    }

    fn parsed(line: &str) -> RoutineAction {
        match Cli::try_parse_from(words(line)).unwrap_or_else(|e| panic!("{line}: {e}")).cmd {
            Cmd::Team { action: TeamAction::Routine { action } } => action,
            _ => panic!("{line} is no routine command"),
        }
    }

    fn miras() -> TeammateRoutines {
        let r = |id: &str, name: &str| Routine {
            id: id.into(),
            name: name.into(),
            on: true,
            when: RoutineWhen::Schedule { at: "9:00".into() },
            text: "Post the board.".into(),
            working_days: true,
            since: 0,
            last_ran: None,
        };
        TeammateRoutines { teammate: "Mira".into(), routines: vec![r("r1", "Standup"), r("r2", "Twin"), r("r3", "twin")] }
    }

    fn refused(line: &str) -> String {
        made(&parsed(line), &miras()).unwrap_err().to_string()
    }

    /// X148: every routine command the skill shows an agent is one the CLI
    /// takes, and makes a routine.
    #[test]
    fn the_skills_routine_commands_are_ones_the_cli_takes() {
        let lines: Vec<&str> = moonlet_core::hooks::SKILL.lines().filter(|l| l.starts_with("\"$MOONLET_BIN\" team routine ")).collect();
        assert_eq!(lines.len(), 6, "{lines:?}");
        let mut runs_at = Vec::new();
        for line in lines {
            let action = parsed(line);
            if matches!(action, RoutineAction::Add { .. }) {
                runs_at.push(runs(&made(&action, &miras()).unwrap()));
            }
        }
        assert_eq!(runs_at, ["every working day at 9:00", "when a task lands in Todo on Acme", "when the pull request of a session it started merges"]);
    }

    #[test]
    fn a_routine_runs_on_exactly_one_thing() {
        let add = "moonlet team routine add Mira --name New --do x";
        assert_eq!(refused(add), "say when it runs: --at 9:00, --board <name> --column <name>, or --pr ready|merged");
        assert_eq!(refused(&format!("{add} --at 9:00 --pr ready")), "a routine runs on one thing: --at, --board with --column, or --pr");
        assert_eq!(refused(&format!("{add} --board Acme")), "give --board and --column together");
        assert_eq!(refused("moonlet team routine set Mira Standup"), "nothing to change: give --name, --do, when it runs, --on or --off");
    }

    /// What to do may be a Markdown list.
    #[test]
    fn what_to_do_may_start_with_a_hyphen() {
        for line in ["moonlet team routine add Mira --name New --at 9:00 --do '- Check the board'", "moonlet team routine set Mira r1 --do '- Check the board'"] {
            assert_eq!(made(&parsed(line), &miras()).unwrap().text, "- Check the board");
        }
    }

    /// Two boards may share a name: a column of either will do.
    #[test]
    fn a_column_of_any_board_of_that_name_is_taken() {
        let boards = serde_json::json!({"boards": [{"id": "b1", "name": "Acme", "columns": [{"name": "Todo"}]}, {"id": "b2", "name": "Acme", "columns": [{"name": "Testing"}]}]});
        let on = |column: &str| on_a_board(made(&parsed(&format!("moonlet team routine add Mira --name New --board acme --column {column} --do x")), &miras()).unwrap(), &boards);
        assert_eq!(runs(&on("testing").unwrap().0), "when a task lands in Testing on Acme");
        assert_eq!(on("Done").unwrap_err().to_string(), "Acme has no Done column. Its columns: Todo");
    }

    #[test]
    fn a_change_keeps_what_is_not_given() {
        let r = made(&parsed("moonlet team routine set Mira standup --pr merged"), &miras()).unwrap();
        assert_eq!((r.id.as_str(), r.name.as_str(), r.text.as_str(), runs(&r).as_str()), ("r1", "Standup", "Post the board.", "when the pull request of a session it started merges, on working days"));
    }

    #[test]
    fn a_name_two_routines_share_is_refused_with_their_ids() {
        assert_eq!(refused("moonlet team routine set Mira TWIN --off"), "Mira has more than one routine TWIN; name it by its id: Twin (r2), twin (r3)");
        assert_eq!(made(&parsed("moonlet team routine set Mira r3 --off"), &miras()).unwrap().id, "r3");
    }
}
