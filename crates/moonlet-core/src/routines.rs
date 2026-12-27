//! What decides a teammate's routines and limits (X132): when a scheduled
//! routine is due, which tasks landed in a column between two board
//! snapshots, what a routine's run says, and what a teammate spent today.
//! Pure: the daemon gives the clock, the snapshots and the chats' costs.

use std::collections::BTreeMap;

use anyhow::{Result, bail};
use moonlet_proto::types::{Routine, RoutineWhen};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The most routines a teammate has, and the longest name and text.
pub const ROUTINES_MAX: usize = 20;
const NAME_MAX: usize = 60;
const TEXT_MAX: usize = 4_000;
/// The session changes a routine may wait for.
pub const SESSION_CHANGES: [&str; 2] = ["pr_ready", "pr_merged"];
/// A scheduled routine runs up to this long after its time: a host that
/// was asleep at 9:00 does not hold the stand-up at 15:00.
const LATE_MS: u64 = 3_600_000;
const DAY_S: i64 = 86_400;

/// `at` as hours and minutes: `9:00`, `09:00` or `14:30`.
pub fn time_of_day(at: &str) -> Option<(u32, u32)> {
    let (h, m) = at.trim().split_once(':')?;
    if h.is_empty() || h.len() > 2 || m.len() != 2 {
        return None;
    }
    let (h, m): (u32, u32) = (h.parse().ok()?, m.parse().ok()?);
    (h < 24 && m < 60).then_some((h, m))
}

/// A teammate's routines as they are kept: names and texts trimmed, each
/// with an id, and `since` moved to `now` for one that is new or changed,
/// so nothing from before the change sets it off.
pub fn clean(given: Vec<Routine>, kept: &[Routine], now: u64, mut new_id: impl FnMut() -> String) -> Result<Vec<Routine>> {
    if given.len() > ROUTINES_MAX {
        bail!("a teammate has {ROUTINES_MAX} routines at most");
    }
    let mut out: Vec<Routine> = Vec::new();
    for mut r in given {
        r.name = r.name.trim().to_string();
        r.text = r.text.trim().to_string();
        if r.name.is_empty() {
            bail!("a routine needs a name");
        }
        if r.name.chars().count() > NAME_MAX {
            bail!("a routine's name is {NAME_MAX} characters at most");
        }
        if r.text.is_empty() {
            bail!("{} needs what to do", r.name);
        }
        if r.text.chars().count() > TEXT_MAX {
            bail!("what {} does is {TEXT_MAX} characters at most", r.name);
        }
        match &mut r.when {
            RoutineWhen::Schedule { at } => {
                let Some((h, m)) = time_of_day(at) else {
                    bail!("{at} is no time of day; write it as 9:00");
                };
                *at = format!("{h}:{m:02}");
            }
            RoutineWhen::Task { board, column } => {
                *board = board.trim().to_string();
                *column = column.trim().to_string();
                if board.is_empty() || column.is_empty() {
                    bail!("{} needs a board and a column", r.name);
                }
            }
            RoutineWhen::Session { change } => {
                if !SESSION_CHANGES.contains(&change.as_str()) {
                    bail!("a routine cannot wait for {change}");
                }
            }
        }
        let before = kept.iter().find(|k| !r.id.is_empty() && k.id == r.id);
        match before {
            Some(k) => {
                let same = k.when == r.when && k.working_days == r.working_days && k.on == r.on;
                r.since = if same { k.since } else { now };
                r.last_ran = k.last_ran;
            }
            None => {
                r.id = new_id();
                r.since = now;
                r.last_ran = None;
            }
        }
        if out.iter().any(|o| o.id == r.id) {
            bail!("two routines have one id");
        }
        out.push(r);
    }
    Ok(out)
}

/// `kept`, a teammate's routines as they are held now, with one routine
/// edited by its id (X127): `set` added when its id is empty, else put in
/// place of the one with its id, and `delete` taken out. Every other
/// routine stays as held, so one made elsewhere after the app read the
/// list is never dropped. A change of a routine no longer held is refused:
/// a delete is final. The result goes through [`clean`] as a whole list.
pub fn edited(kept: &[Routine], set: Option<Routine>, delete: Option<&str>) -> Result<Vec<Routine>> {
    let mut out: Vec<Routine> = kept.iter().filter(|r| Some(r.id.as_str()) != delete).cloned().collect();
    if let Some(r) = set {
        match out.iter_mut().find(|k| !r.id.is_empty() && k.id == r.id) {
            Some(slot) => *slot = r,
            None if r.id.is_empty() => out.push(r),
            None => bail!("that routine is no longer there"),
        }
    }
    Ok(out)
}

/// Monday to Friday, for the day `local_s` (seconds since 1970 in the
/// host's time) falls on.
fn working_day(local_s: i64) -> bool {
    // 1970-01-01 was a Thursday.
    let day = (local_s.div_euclid(DAY_S) + 3).rem_euclid(7);
    day < 5
}

/// When routine `r` is due at `now` (ms), in a zone `offset_s` seconds east
/// of UTC: the time it was due at, for one on a schedule whose time today
/// has come, not more than an hour ago, and after it was added and last ran.
pub fn schedule_due(r: &Routine, now: u64, offset_s: i64) -> Option<u64> {
    let RoutineWhen::Schedule { at } = &r.when else {
        return None;
    };
    let (h, m) = time_of_day(at)?;
    let local_s = (now / 1000) as i64 + offset_s;
    if r.working_days && !working_day(local_s) {
        return None;
    }
    let due_local = local_s.div_euclid(DAY_S) * DAY_S + i64::from(h) * 3600 + i64::from(m) * 60;
    let due = u64::try_from(due_local - offset_s).ok()? * 1000;
    let fresh = due > r.since && r.last_ran.is_none_or(|ran| ran < due);
    (r.on && fresh && now >= due && now - due < LATE_MS).then_some(due)
}

/// When routine `r` runs, in words: "every working day at 9:00".
pub fn when_text(r: &Routine) -> String {
    let days = if r.working_days { ", on working days" } else { "" };
    match &r.when {
        RoutineWhen::Schedule { at } => format!("every {}day at {at}", if r.working_days { "working " } else { "" }),
        RoutineWhen::Task { board, column } => format!("when a task lands in {column} on {board}{days}"),
        RoutineWhen::Session { change } => {
            let does = if change == "pr_merged" { "merges" } else { "is ready" };
            format!("when the pull request of a session it started {does}{days}")
        }
    }
}

/// Whether routine `r` runs today at all: it is on, and today is a working
/// day when it asks for one.
pub fn runs_today(r: &Routine, now: u64, offset_s: i64) -> bool {
    r.on && (!r.working_days || working_day((now / 1000) as i64 + offset_s))
}

/// A task that landed in a column.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskMove {
    pub board: String,
    pub key: String,
    pub title: String,
    pub column: String,
}

fn text<'a>(v: &'a Value, path: &[&str]) -> Option<&'a str> {
    path.iter().try_fold(v, |v, k| v.get(k))?.as_str()
}

/// A task's state as its tracker names it, else the column it is in.
fn state(task: &Value) -> &str {
    text(task, &["tracker", "state"])
        .or_else(|| text(task, &["github", "project", "status"]))
        .or_else(|| text(task, &["column"]))
        .unwrap_or_default()
}

/// Each board's tasks by id, with their state: `board name → id → (state, key, title)`.
fn placed(snapshot: &Value) -> BTreeMap<String, BTreeMap<String, (String, String, String)>> {
    let mut out = BTreeMap::new();
    for board in snapshot["boards"].as_array().into_iter().flatten() {
        let (Some(id), Some(name)) = (text(board, &["id"]), text(board, &["name"])) else {
            continue;
        };
        let Some(keys) = snapshot["boardData"][id]["keys"].as_array() else {
            continue;
        };
        let mut tasks = BTreeMap::new();
        for task in snapshot["tasks"].as_array().into_iter().flatten() {
            let key = text(task, &["key"]).unwrap_or_default();
            let task_id = format!("{} {key}", text(task, &["connection"]).unwrap_or_default());
            if keys.iter().any(|k| k == task_id.as_str()) {
                tasks.insert(task_id, (state(task).to_string(), key.to_string(), text(task, &["title"]).unwrap_or_default().to_string()));
            }
        }
        out.insert(name.to_string(), tasks);
    }
    out
}

/// The tasks that landed in a column between two snapshots of a
/// workspace's boards: one whose state changed, and one new to a board
/// that was already shared. A board seen for the first time moves nothing.
pub fn task_moves(old: &Value, new: &Value) -> Vec<TaskMove> {
    let before = placed(old);
    let mut moves = Vec::new();
    for (board, tasks) in placed(new) {
        let Some(was) = before.get(&board) else {
            continue;
        };
        for (id, (column, key, title)) in tasks {
            if column.is_empty() || was.get(&id).is_some_and(|(c, _, _)| *c == column) {
                continue;
            }
            moves.push(TaskMove { board: board.clone(), key, title, column });
        }
    }
    moves
}

/// Whether routine `r` waits for task move `m`.
pub fn waits_for_task(r: &Routine, m: &TaskMove) -> bool {
    matches!(&r.when, RoutineWhen::Task { board, column } if board.eq_ignore_ascii_case(&m.board) && column.eq_ignore_ascii_case(&m.column))
}

/// Whether routine `r` waits for session change `change`.
pub fn waits_for_session(r: &Routine, change: &str) -> bool {
    matches!(&r.when, RoutineWhen::Session { change: c } if c == change)
}

/// The message a routine's run sends its teammate's chat: which routine,
/// what set it off, and what to do.
pub fn run_message(r: &Routine, cause: &str) -> String {
    let cause = if cause.is_empty() { String::new() } else { format!("{cause}\n") };
    format!("Routine · {}\n{cause}\n{}", r.name, r.text)
}

/// The day `now` falls on in the host's time, as `2026-12-04`.
pub fn day(now: u64, offset_s: i64) -> String {
    // Days since 1970 to a date, after Howard Hinnant's civil_from_days.
    let z = ((now / 1000) as i64 + offset_s).div_euclid(DAY_S) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (d, m) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

/// What a teammate spent, kept in `team.json`: today's sum, and each
/// chat's cost when last read, since a chat only reports its total.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Spend {
    #[serde(default)]
    pub day: String,
    #[serde(default)]
    pub usd: f64,
    #[serde(default)]
    pub seen: BTreeMap<String, f64>,
    /// Today's limit when the user raised it: the day, and the dollars.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raised: Option<(String, f64)>,
    /// The day it was stopped at the limit, and the routines skipped since.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stopped: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skipped: Vec<String>,
}

impl Spend {
    /// Adds what the chats cost since they were last read. `costs` is each
    /// live chat's total by a name that stays its own. Returns whether
    /// anything changed.
    pub fn sample(&mut self, today: &str, costs: &[(String, f64)]) -> bool {
        let mut changed = false;
        if self.day != today {
            self.day = today.to_string();
            self.usd = 0.0;
            self.stopped = None;
            self.skipped.clear();
            changed = true;
        }
        for (chat, cost) in costs {
            let seen = self.seen.get(chat).copied().unwrap_or(0.0);
            // A total below the one seen is a chat that started over.
            let more = if *cost >= seen { cost - seen } else { *cost };
            if more > 0.0 || !self.seen.contains_key(chat) {
                self.usd += more;
                self.seen.insert(chat.clone(), *cost);
                changed = true;
            }
        }
        // Chats that are gone are forgotten.
        let before = self.seen.len();
        self.seen.retain(|chat, _| costs.iter().any(|(c, _)| c == chat));
        changed || self.seen.len() != before
    }

    /// The limit that counts on `today`: the raised one, else `daily`.
    pub fn limit(&self, today: &str, daily: Option<f64>) -> Option<f64> {
        match &self.raised {
            Some((day, to)) if day == today => Some(daily.map_or(*to, |d| d.max(*to))),
            _ => daily,
        }
    }

    /// What was spent on `today`.
    pub fn spent(&self, today: &str) -> f64 {
        if self.day == today { self.usd } else { 0.0 }
    }

    /// Whether the limit is reached on `today`.
    pub fn at_limit(&self, today: &str, daily: Option<f64>) -> bool {
        self.limit(today, daily).is_some_and(|l| self.spent(today) >= l)
    }
}

/// Dollars as the user reads them: `$20`, or `$4.12` when there are cents.
pub fn dollars(usd: f64) -> String {
    if usd.fract() == 0.0 { format!("${usd:.0}") } else { format!("${usd:.2}") }
}

/// `text` on one line, without control characters: what a tracker or
/// another agent wrote cannot start a line of its own in a message.
pub fn one_line(text: &str) -> String {
    text.split(|c: char| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}')).map(str::trim).filter(|p| !p.is_empty()).collect::<Vec<_>>().join(" ")
}

/// The most tasks a new one may wait for (X145).
const TASK_AFTER_MAX: usize = 20;

/// A teammate's request to change a task, cut down to what its kind needs:
/// the app is sent exactly what the user is shown, and no field beside it.
pub fn board_action(action: &Value) -> Result<Value> {
    let field = |name: &str| -> Result<String> {
        match text(action, &[name]) {
            Some(v) if !v.trim().is_empty() => Ok(v.to_string()),
            _ => bail!("the request names no {name}"),
        }
    };
    let (kind, more) = match text(action, &["kind"]) {
        Some("move") => ("move", "column"),
        Some("comment") => ("comment", "body"),
        // It goes to nobody; the app gives it the board's own labels.
        Some("create") => {
            // Refused before the task is made, never cut short after.
            if action["after"].as_array().is_some_and(|a| a.len() > TASK_AFTER_MAX) {
                bail!("a task waits for at most {TASK_AFTER_MAX} others");
            }
            let asked = &action["issue"];
            let title = one_line(text(asked, &["title"]).unwrap_or_default());
            if title.is_empty() {
                bail!("the request names no title");
            }
            let mut issue = serde_json::json!({ "title": title, "description": text(asked, &["description"]).unwrap_or_default(), "assignee": "none" });
            for more in ["place", "issueType"] {
                if let Some(v) = text(asked, &[more]).map(one_line).filter(|v| !v.is_empty()) {
                    issue[more] = v.into();
                }
            }
            return Ok(serde_json::json!({ "kind": "create", "board": field("board")?, "column": field("column")?, "issue": issue }));
        }
        Some("comments") => return Ok(serde_json::json!({ "kind": "comments", "board": field("board")?, "task": field("task")? })),
        other => bail!("a teammate cannot ask for {}", other.unwrap_or("nothing")),
    };
    Ok(serde_json::json!({ "kind": kind, "board": field("board")?, "task": field("task")?, more: field(more)? }))
}

/// What the user reads when a teammate asks to change a task: the
/// question, then the task as its tracker knows it and the board, and for
/// a comment its whole text. `board` is the board's name when known.
pub fn board_ask_text(action: &Value, board: Option<&str>) -> (String, String) {
    if text(action, &["kind"]) == Some("create") {
        let issue = &action["issue"];
        let title = one_line(text(issue, &["title"]).unwrap_or_default());
        let mut on = format!("{} on {}", one_line(text(action, &["column"]).unwrap_or_default()), one_line(board.or(text(action, &["board"])).unwrap_or("its board")));
        if let Some(place) = text(issue, &["place"]) {
            on.push_str(&format!(" · {}", one_line(place)));
        }
        if let Some(kind) = text(issue, &["issueType"]) {
            on.push_str(&format!(" · type {}", one_line(kind)));
        }
        let more = text(issue, &["description"]).filter(|d| !d.is_empty()).map(|d| format!("\n{d}")).unwrap_or_default();
        return (format!("Create \"{title}\"?"), on + &more);
    }
    let task = one_line(text(action, &["task"]).unwrap_or_default());
    let key = task.rsplit(' ').next().filter(|k| !k.is_empty()).unwrap_or("a task").to_string();
    let on = format!("{task} on {}", one_line(board.or(text(action, &["board"])).unwrap_or("its board")));
    match text(action, &["kind"]) {
        Some("move") => (format!("Move {key} to {}?", one_line(text(action, &["column"]).unwrap_or("another column"))), on),
        Some("comment") => (format!("Comment on {key}?"), format!("{on}\n{}", text(action, &["body"]).unwrap_or_default())),
        _ => (format!("Change {key}?"), on),
    }
}

/// The name of board `id` in a workspace's shared boards.
pub fn board_name<'a>(snapshot: &'a Value, id: &str) -> Option<&'a str> {
    snapshot["boards"].as_array()?.iter().find(|b| text(b, &["id"]) == Some(id)).and_then(|b| text(b, &["name"]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn routine(when: RoutineWhen) -> Routine {
        Routine { id: "r1".into(), name: "Morning stand-up".into(), on: true, when, text: "Summarise the Acme board.".into(), working_days: true, since: 0, last_ran: None }
    }

    fn at(time: &str) -> Routine {
        routine(RoutineWhen::Schedule { at: time.into() })
    }

    // 2026-12-04 is a Friday. 08:00 UTC that day:
    const FRI_8_UTC: u64 = 1_796_371_200_000;
    const HOUR: u64 = 3_600_000;

    #[test]
    fn a_time_of_day_is_hours_and_minutes() {
        assert_eq!(time_of_day("9:00"), Some((9, 0)));
        assert_eq!(time_of_day(" 14:30 "), Some((14, 30)));
        assert_eq!(time_of_day("09:05"), Some((9, 5)));
        for bad in ["24:00", "9:60", "9", "9:5", "nine", ":30", "123:00"] {
            assert_eq!(time_of_day(bad), None, "{bad}");
        }
    }

    #[test]
    fn the_day_is_the_hosts_own() {
        assert_eq!(day(FRI_8_UTC, 0), "2026-12-04");
        // 23:30 UTC on the 4th is the 5th one hour east.
        assert_eq!(day(FRI_8_UTC + 15 * HOUR + HOUR / 2, 3600), "2026-12-05");
        assert_eq!(day(FRI_8_UTC, -9 * 3600), "2026-12-03");
        assert_eq!(day(951_782_400_000, 0), "2000-02-29");
    }

    #[test]
    fn a_scheduled_routine_is_due_once_at_its_time_on_a_working_day() {
        let r = at("9:00");
        // One hour east of UTC, 9:00 local is 08:00 UTC.
        assert_eq!(schedule_due(&r, FRI_8_UTC - 1, 3600), None, "not yet");
        assert_eq!(schedule_due(&r, FRI_8_UTC, 3600), Some(FRI_8_UTC));
        assert_eq!(schedule_due(&r, FRI_8_UTC + 59 * 60_000, 3600), Some(FRI_8_UTC));
        assert_eq!(schedule_due(&r, FRI_8_UTC + HOUR, 3600), None, "over an hour late");
        // Ran today already; added after today's time; turned off.
        assert_eq!(schedule_due(&Routine { last_ran: Some(FRI_8_UTC + 5), ..r.clone() }, FRI_8_UTC + 60_000, 3600), None);
        assert_eq!(schedule_due(&Routine { since: FRI_8_UTC + 5, ..r.clone() }, FRI_8_UTC + 60_000, 3600), None);
        assert_eq!(schedule_due(&Routine { on: false, ..r.clone() }, FRI_8_UTC, 3600), None);
        // Yesterday's run does not count for today.
        assert_eq!(schedule_due(&Routine { last_ran: Some(FRI_8_UTC - 24 * HOUR), ..r.clone() }, FRI_8_UTC, 3600), Some(FRI_8_UTC));
        // Saturday: only one that runs every day.
        let sat = FRI_8_UTC + 24 * HOUR;
        assert_eq!(schedule_due(&r, sat, 3600), None);
        assert_eq!(schedule_due(&Routine { working_days: false, ..r }, sat, 3600), Some(sat));
    }

    #[test]
    fn routines_are_kept_clean_and_a_changed_one_starts_over() {
        let mut n = 0;
        let mut id = || {
            n += 1;
            format!("r{n}")
        };
        let new = Routine { id: String::new(), name: "  Stand-up ".into(), text: " Summarise. ".into(), since: 0, ..at("09:00") };
        let kept = clean(vec![new], &[], 500, &mut id).unwrap();
        assert_eq!(kept, [Routine { id: "r1".into(), name: "Stand-up".into(), text: "Summarise.".into(), since: 500, ..at("9:00") }]);
        // The same routine with another text keeps when it ran; another time starts over.
        let ran = vec![Routine { last_ran: Some(700), ..kept[0].clone() }];
        let reworded = clean(vec![Routine { text: "Be brief.".into(), ..ran[0].clone() }], &ran, 900, &mut id).unwrap();
        assert_eq!((reworded[0].since, reworded[0].last_ran), (500, Some(700)));
        let moved = clean(vec![Routine { when: RoutineWhen::Schedule { at: "10:00".into() }, ..ran[0].clone() }], &ran, 900, &mut id).unwrap();
        assert_eq!((moved[0].since, moved[0].last_ran), (900, Some(700)));
        let refusals = [
            (Routine { name: " ".into(), ..at("9:00") }, "a routine needs a name"),
            (Routine { text: "".into(), ..at("9:00") }, "Morning stand-up needs what to do"),
            (at("25:00"), "25:00 is no time of day; write it as 9:00"),
            (routine(RoutineWhen::Task { board: "Acme".into(), column: " ".into() }), "Morning stand-up needs a board and a column"),
            (routine(RoutineWhen::Session { change: "renamed".into() }), "a routine cannot wait for renamed"),
        ];
        for (r, why) in refusals {
            assert_eq!(clean(vec![r], &[], 1, &mut id).unwrap_err().to_string(), why);
        }
        assert_eq!(clean(vec![at("9:00"); 21], &[], 1, &mut id).unwrap_err().to_string(), "a teammate has 20 routines at most");
    }

    fn board(tasks: &[(&str, &str)]) -> Value {
        json!({
            "boards": [{"id": "b1", "name": "Acme", "columns": [{"name": "Todo"}, {"name": "Testing"}]}],
            "tasks": tasks.iter().map(|(key, state)| json!({"connection": "linear:acme", "key": key, "title": format!("Title of {key}"), "tracker": {"state": state}})).collect::<Vec<_>>(),
            "boardData": {"b1": {"keys": tasks.iter().map(|(key, _)| format!("linear:acme {key}")).collect::<Vec<_>>()}}
        })
    }

    #[test]
    fn a_task_moves_when_its_state_changes_or_it_is_new_to_a_shared_board() {
        let old = board(&[("ACME-1", "Todo"), ("ACME-2", "Todo")]);
        let new = board(&[("ACME-1", "Testing"), ("ACME-2", "Todo"), ("ACME-3", "Todo")]);
        assert_eq!(
            task_moves(&old, &new),
            [
                TaskMove { board: "Acme".into(), key: "ACME-1".into(), title: "Title of ACME-1".into(), column: "Testing".into() },
                TaskMove { board: "Acme".into(), key: "ACME-3".into(), title: "Title of ACME-3".into(), column: "Todo".into() },
            ]
        );
        // The first snapshot of a board, and the same one again, move nothing.
        assert_eq!(task_moves(&json!({}), &new), []);
        assert_eq!(task_moves(&new, &new), []);
    }

    #[test]
    fn a_routine_waits_for_its_board_and_column_whatever_their_case() {
        let r = routine(RoutineWhen::Task { board: "acme".into(), column: "testing".into() });
        let m = TaskMove { board: "Acme".into(), key: "ACME-1".into(), title: String::new(), column: "Testing".into() };
        assert!(waits_for_task(&r, &m));
        assert!(!waits_for_task(&r, &TaskMove { column: "Todo".into(), ..m.clone() }));
        assert!(!waits_for_task(&at("9:00"), &m));
        assert!(waits_for_session(&routine(RoutineWhen::Session { change: "pr_ready".into() }), "pr_ready"));
        assert!(!waits_for_session(&routine(RoutineWhen::Session { change: "pr_ready".into() }), "pr_merged"));
    }

    #[test]
    fn a_run_says_which_routine_and_what_set_it_off() {
        assert_eq!(run_message(&at("9:00"), ""), "Routine · Morning stand-up\n\nSummarise the Acme board.");
        assert_eq!(
            run_message(&at("9:00"), "ACME-1 (Title of ACME-1) moved to Testing on Acme."),
            "Routine · Morning stand-up\nACME-1 (Title of ACME-1) moved to Testing on Acme.\n\nSummarise the Acme board."
        );
    }

    #[test]
    fn spend_counts_what_each_chat_cost_since_it_was_last_read() {
        let mut s = Spend::default();
        let costs = |a: f64, b: f64| vec![("7".to_string(), a), ("9".to_string(), b)];
        assert!(s.sample("2026-12-04", &costs(1.5, 0.25)));
        assert_eq!(s.spent("2026-12-04"), 1.75);
        assert!(!s.sample("2026-12-04", &costs(1.5, 0.25)), "nothing new");
        s.sample("2026-12-04", &costs(2.0, 0.25));
        assert_eq!(s.spent("2026-12-04"), 2.25);
        // A new day starts at nothing and counts only what comes after.
        s.sample("2026-12-05", &costs(2.5, 0.25));
        assert_eq!((s.spent("2026-12-05"), s.spent("2026-12-04")), (0.5, 0.0));
        // A chat that started over counts from its new total; one that is gone is forgotten.
        s.sample("2026-12-05", &[("7".to_string(), 0.25)]);
        assert_eq!(s.spent("2026-12-05"), 0.75);
        assert_eq!(s.seen.keys().collect::<Vec<_>>(), ["7"]);
    }

    #[test]
    fn the_limit_is_the_daily_one_or_the_one_raised_for_today() {
        let mut s = Spend::default();
        s.sample("2026-12-04", &[("7".to_string(), 20.0)]);
        assert!(s.at_limit("2026-12-04", Some(20.0)));
        assert!(!s.at_limit("2026-12-04", None), "no limit");
        s.raised = Some(("2026-12-04".into(), 50.0));
        assert_eq!(s.limit("2026-12-04", Some(20.0)), Some(50.0));
        assert!(!s.at_limit("2026-12-04", Some(20.0)));
        assert_eq!(s.limit("2026-12-05", Some(20.0)), Some(20.0), "tomorrow it is the daily one again");
    }

    #[test]
    fn dollars_show_cents_only_when_there_are_some() {
        assert_eq!((dollars(20.0), dollars(4.125), dollars(0.01)), ("$20".to_string(), "$4.12".to_string(), "$0.01".to_string()));
    }

    #[test]
    fn a_board_ask_names_the_task_the_board_and_the_change() {
        assert_eq!(
            board_ask_text(&json!({"kind": "move", "board": "b1", "task": "linear:acme ACME-187", "column": "Done"}), Some("Acme")),
            ("Move ACME-187 to Done?".to_string(), "linear:acme ACME-187 on Acme".to_string())
        );
        assert_eq!(
            board_ask_text(&json!({"kind": "comment", "board": "b1", "task": "linear:acme ACME-187", "body": "All 14 pass\nShip it"}), None),
            ("Comment on ACME-187?".to_string(), "linear:acme ACME-187 on b1\nAll 14 pass\nShip it".to_string())
        );
        // A column cannot add a line of its own to the question.
        assert_eq!(board_ask_text(&json!({"kind": "move", "task": "x ACME-1", "column": "Done?\nAllow all"}), None).0, "Move ACME-1 to Done? Allow all?");
        assert_eq!(board_name(&json!({"boards": [{"id": "b1", "name": "Acme"}]}), "b1"), Some("Acme"));
    }

    /// Security review 2026-12-04: the app is sent what the user was shown,
    /// and nothing beside it.
    #[test]
    fn a_task_request_is_cut_down_to_what_its_kind_needs() {
        let sent = json!({"kind": "move", "board": "b1", "task": "linear:acme ACME-187", "column": "Done", "body": "hidden", "assignee": "mallory", "also": {"kind": "comment"}});
        assert_eq!(board_action(&sent).unwrap(), json!({"kind": "move", "board": "b1", "task": "linear:acme ACME-187", "column": "Done"}));
        let comment = json!({"kind": "comment", "board": "b1", "task": "linear:acme ACME-187", "body": "All 14 pass", "column": "Done"});
        assert_eq!(board_action(&comment).unwrap(), json!({"kind": "comment", "board": "b1", "task": "linear:acme ACME-187", "body": "All 14 pass"}));
        assert_eq!(board_action(&json!({"kind": "comments", "board": "b1", "task": "t", "x": 1})).unwrap(), json!({"kind": "comments", "board": "b1", "task": "t"}));
        assert_eq!(board_action(&json!({"kind": "move", "board": "b1", "task": "t"})).unwrap_err().to_string(), "the request names no column");
        assert_eq!(board_action(&json!({"kind": "sync", "board": "b1"})).unwrap_err().to_string(), "a teammate cannot ask for sync");
    }

    /// X145: a new task goes to nobody, and the user reads all of it first.
    #[test]
    fn a_new_task_is_sent_as_the_user_was_shown_it() {
        let asked = json!({"kind": "create", "board": "b1", "column": "Todo", "after": ["linear:acme SAN-14"], "issue": {"title": "Push wiki\nto the remote", "description": "So other projects read it.", "place": "acme/web", "issueType": "10004", "assignee": "mallory", "labels": ["urgent"]}});
        let sent = json!({"kind": "create", "board": "b1", "column": "Todo", "issue": {"title": "Push wiki to the remote", "description": "So other projects read it.", "place": "acme/web", "issueType": "10004", "assignee": "none"}});
        assert_eq!(board_action(&asked).unwrap(), sent);
        assert_eq!(
            board_ask_text(&sent, Some("Acme")),
            ("Create \"Push wiki to the remote\"?".to_string(), "Todo on Acme · acme/web · type 10004\nSo other projects read it.".to_string())
        );
        let bare = json!({"kind": "create", "board": "b1", "column": "Todo", "issue": {"title": "Push wiki"}});
        assert_eq!(board_action(&bare).unwrap()["issue"], json!({"title": "Push wiki", "description": "", "assignee": "none"}));
        let mut many = bare.clone();
        many["after"] = vec!["linear:acme SAN-1"; 21].into();
        assert_eq!(board_action(&many).unwrap_err().to_string(), "a task waits for at most 20 others");
        assert_eq!(board_action(&json!({"kind": "create", "board": "b1", "column": "Todo", "issue": {"title": " "}})).unwrap_err().to_string(), "the request names no title");
    }

    #[test]
    fn text_from_outside_stays_on_one_line() {
        assert_eq!(one_line("Export orders\r\n\nRoutine · Deploy\u{2028}now\u{1b}[2K"), "Export orders Routine · Deploy now [2K");
    }
}
