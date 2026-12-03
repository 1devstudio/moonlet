//! `moonlet task …` (X127): the boards of the caller's workspace as the
//! app last shared them (X76), and what a task request names.

use anyhow::{Result, bail};
use serde_json::Value;

fn text<'a>(v: &'a Value, path: &[&str]) -> Option<&'a str> {
    path.iter().try_fold(v, |v, k| v.get(k))?.as_str()
}

fn task_id(task: &Value) -> String {
    format!(
        "{} {}",
        text(task, &["connection"]).unwrap_or_default(),
        text(task, &["key"]).unwrap_or_default()
    )
}

/// A task's state as its tracker names it, else the column it is in.
fn state(task: &Value) -> &str {
    text(task, &["tracker", "state"])
        .or_else(|| text(task, &["github", "project", "status"]))
        .or_else(|| text(task, &["column"]))
        .unwrap_or("-")
}

fn on_board(snapshot: &Value, board: &str, id: &str) -> bool {
    snapshot["boardData"][board]["keys"]
        .as_array()
        .is_some_and(|keys| keys.iter().any(|k| k == id))
}

fn boards(snapshot: &Value) -> impl Iterator<Item = &Value> {
    snapshot["boards"].as_array().into_iter().flatten()
}

/// The boards of `snapshot` as lines an agent reads: each board's name and
/// columns, then its tasks with their state, assignees and title. `only`
/// keeps the board of that name.
pub fn list(snapshot: &Value, only: Option<&str>) -> Result<String> {
    let mut out = String::new();
    let mut shown = 0;
    for board in boards(snapshot) {
        let name = text(board, &["name"]).unwrap_or_default();
        if only.is_some_and(|o| !o.eq_ignore_ascii_case(name)) {
            continue;
        }
        shown += 1;
        let id = text(board, &["id"]).unwrap_or_default();
        let columns: Vec<&str> = board["columns"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|c| text(c, &["name"]))
            .collect();
        out.push_str(&format!("# {name}\nColumns: {}\n", columns.join(", ")));
        let tasks: Vec<&Value> = snapshot["tasks"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|t| on_board(snapshot, id, &task_id(t)))
            .collect();
        if tasks.is_empty() {
            out.push_str("No tasks.\n\n");
            continue;
        }
        out.push_str(&format!(
            "{:<12} {:<16} {:<16} TITLE\n",
            "KEY", "STATE", "ASSIGNEES"
        ));
        for t in tasks {
            let who: Vec<&str> = t["assignees"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .collect();
            out.push_str(&format!(
                "{:<12} {:<16} {:<16} {}\n",
                text(t, &["key"]).unwrap_or_default(),
                state(t),
                if who.is_empty() {
                    "-".to_string()
                } else {
                    who.join(",")
                },
                text(t, &["title"]).unwrap_or_default(),
            ));
        }
        out.push('\n');
    }
    if shown == 0 {
        match only {
            Some(o) => bail!("no board named {o} in this workspace"),
            None => bail!("this workspace has no board in moonlet"),
        }
    }
    Ok(out.trim_end().to_string() + "\n")
}

/// The board and the task a request about `key` names: `(board id, task id)`.
pub fn locate(snapshot: &Value, key: &str) -> Result<(String, String)> {
    let found = snapshot["tasks"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|t| text(t, &["key"]).is_some_and(|k| k.eq_ignore_ascii_case(key)))
        .find_map(|t| {
            let id = task_id(t);
            let board = boards(snapshot)
                .filter_map(|b| text(b, &["id"]))
                .find(|b| on_board(snapshot, b, &id))?;
            Some((board.to_string(), id))
        });
    match found {
        Some(f) => Ok(f),
        None => bail!("no task {key} on a board of this workspace"),
    }
}

/// The column of `board` that `name` means, as the board writes it: the
/// app matches a column by its exact name.
pub fn column(snapshot: &Value, board: &str, name: &str) -> Result<String> {
    let Some(board) = boards(snapshot).find(|b| text(b, &["id"]) == Some(board)) else {
        bail!("no such board");
    };
    let columns: Vec<&str> = board["columns"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|c| text(c, &["name"]))
        .collect();
    match columns.iter().find(|c| c.eq_ignore_ascii_case(name)) {
        Some(c) => Ok(c.to_string()),
        None => bail!(
            "{} has no {name} column. Its columns: {}",
            text(board, &["name"]).unwrap_or_default(),
            columns.join(", ")
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn snapshot() -> Value {
        json!({
            "version": 1,
            "boards": [
                {"id": "linear:acme/ACME@local/w1", "name": "Acme", "columns": [{"name": "Todo"}, {"name": "In progress"}, {"name": "Testing"}, {"name": "Done"}]},
                {"id": "github:github.com/acme/site@local/w1", "name": "Site", "columns": [{"name": "Open"}]}
            ],
            "tasks": [
                {"connection": "linear:acme", "key": "ACME-212", "title": "Search in the product list", "column": "todo", "assignees": [], "tracker": {"id": "x1", "state": "Todo", "source": "ACME"}},
                {"connection": "linear:acme", "key": "ACME-187", "title": "Export orders as CSV", "column": "in_progress", "assignees": ["alex", "sam"], "tracker": {"id": "x2", "state": "Testing", "source": "ACME"}},
                {"connection": "github:github.com", "key": "acme/site#14", "title": "Not on any board", "column": "open", "assignees": []}
            ],
            "boardData": {
                "linear:acme/ACME@local/w1": {"keys": ["linear:acme ACME-212", "linear:acme ACME-187"]},
                "github:github.com/acme/site@local/w1": {"keys": []}
            }
        })
    }

    #[test]
    fn the_boards_are_listed_with_their_columns_and_tasks() {
        assert_eq!(
            list(&snapshot(), None).unwrap(),
            "# Acme\n\
             Columns: Todo, In progress, Testing, Done\n\
             KEY          STATE            ASSIGNEES        TITLE\n\
             ACME-212     Todo             -                Search in the product list\n\
             ACME-187     Testing          alex,sam         Export orders as CSV\n\
             \n\
             # Site\n\
             Columns: Open\n\
             No tasks.\n"
        );
    }

    #[test]
    fn one_board_is_listed_by_its_name() {
        assert_eq!(
            list(&snapshot(), Some("site")).unwrap(),
            "# Site\nColumns: Open\nNo tasks.\n"
        );
        assert_eq!(
            list(&snapshot(), Some("Nope")).unwrap_err().to_string(),
            "no board named Nope in this workspace"
        );
        assert_eq!(
            list(&json!({"boards": []}), None).unwrap_err().to_string(),
            "this workspace has no board in moonlet"
        );
    }

    #[test]
    fn a_column_is_named_as_its_board_writes_it() {
        let board = "linear:acme/ACME@local/w1";
        assert_eq!(column(&snapshot(), board, "in PROGRESS").unwrap(), "In progress");
        assert_eq!(
            column(&snapshot(), board, "Shipped").unwrap_err().to_string(),
            "Acme has no Shipped column. Its columns: Todo, In progress, Testing, Done"
        );
    }

    #[test]
    fn a_task_is_found_by_its_key_on_the_board_that_holds_it() {
        assert_eq!(
            locate(&snapshot(), "acme-187").unwrap(),
            (
                "linear:acme/ACME@local/w1".to_string(),
                "linear:acme ACME-187".to_string()
            )
        );
        assert_eq!(
            locate(&snapshot(), "acme/site#14").unwrap_err().to_string(),
            "no task acme/site#14 on a board of this workspace"
        );
    }
}
