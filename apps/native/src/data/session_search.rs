//! "Sessões passadas" (`SessionSearchDialog`, `search_sessions`): the
//! database's full-text search over titles and what the sessions said,
//! read directly; with no query, the recent sessions of every task.

use std::path::Path;
use std::thread::JoinHandle;

use dcc_core::domain::session::SessionSearchResult;
use dcc_infra::db::SqliteSessionRepo;

use super::desktop_api::{DesktopApi, encode};
use super::machine_lists::{self, Reach};

/// The dialog's `limit: 40`.
pub const LIMIT: usize = 40;

/// This Mac's conversations and each answering machine's.
pub fn search(db_path: &Path, query: &str) -> anyhow::Result<Vec<SessionSearchResult>> {
    if !db_path.exists() {
        return Ok(Vec::new());
    }
    let machines = ask_machines(query);
    let mine = SqliteSessionRepo::open_read_only(db_path)?.search_sessions(query, LIMIT)?;
    let mut found = vec![mine];
    found.extend(
        machines
            .into_iter()
            .filter_map(|machine| machine.join().ok()),
    );
    Ok(joined(found, query))
}

/// Each machine searches its own, at the same time; one that does not
/// answer adds nothing.
fn ask_machines(query: &str) -> Vec<JoinHandle<Vec<SessionSearchResult>>> {
    let here = (!cfg!(test)).then(DesktopApi::load).flatten();
    let Some(here) = here else {
        return Vec::new();
    };
    let path = format!("/api/v1/session-search?q={}&limit={LIMIT}", encode(query));
    machine_lists::current()
        .into_iter()
        .filter(|machine| machine.reach == Reach::Online)
        .map(|machine| {
            let (api, path) = (here.on_machine(&machine.machine), path.clone());
            std::thread::spawn(move || {
                api.get(&path)
                    .ok()
                    .and_then(|answer| serde_json::from_value(answer.get("sessions")?.clone()).ok())
                    .unwrap_or_default()
            })
        })
        .collect()
}

/// The computers' lists as one. Recent conversations go by date; a
/// search's best matches come first, so each computer's best, then each
/// one's second (their scores do not compare).
fn joined(found: Vec<Vec<SessionSearchResult>>, query: &str) -> Vec<SessionSearchResult> {
    let mut ranked: Vec<(usize, SessionSearchResult)> = found
        .into_iter()
        .flat_map(|list| list.into_iter().enumerate())
        .collect();
    let searched = !query.trim().is_empty();
    ranked.sort_by(|(left_at, left), (right_at, right)| {
        let rank = if searched {
            left_at.cmp(right_at)
        } else {
            std::cmp::Ordering::Equal
        };
        rank.then_with(|| right.updated_at.cmp(&left.updated_at))
    });
    ranked.truncate(LIMIT);
    ranked.into_iter().map(|(_, result)| result).collect()
}

/// `workspaceLabel`: "task · branch", either alone, else the task's id.
pub fn workspace_label(result: &SessionSearchResult) -> String {
    let name = result
        .workspace_name
        .as_deref()
        .map(str::trim)
        .filter(|name| !name.is_empty());
    let branch = result
        .workspace_branch
        .as_deref()
        .map(str::trim)
        .filter(|branch| !branch.is_empty());
    match (name, branch) {
        (Some(name), Some(branch)) => format!("{name} · {branch}"),
        (Some(name), None) => name.to_string(),
        (None, Some(branch)) => branch.to_string(),
        (None, None) => result.workspace_id.0.clone(),
    }
}

const MONTHS_PT: [&str; 12] = [
    "jan.", "fev.", "mar.", "abr.", "mai.", "jun.", "jul.", "ago.", "set.", "out.", "nov.", "dez.",
];
const MONTHS_EN: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// `Intl.DateTimeFormat(…, { dateStyle: "medium", timeStyle: "short" })`.
pub fn updated_at_label(value: &str, english: bool) -> String {
    use chrono::{Datelike, Timelike};
    let Ok(at) = chrono::DateTime::parse_from_rfc3339(value) else {
        return value.to_string();
    };
    let at = at.with_timezone(&chrono::Local);
    let month = at.month0() as usize;
    if english {
        let hour = match at.hour() % 12 {
            0 => 12,
            hour => hour,
        };
        let meridiem = if at.hour() < 12 { "AM" } else { "PM" };
        format!(
            "{} {}, {}, {hour}:{:02} {meridiem}",
            MONTHS_EN[month],
            at.day(),
            at.year(),
            at.minute()
        )
    } else {
        format!(
            "{} de {} de {}, {:02}:{:02}",
            at.day(),
            MONTHS_PT[month],
            at.year(),
            at.hour(),
            at.minute()
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_date_reads_like_intl_medium_and_short() {
        let local = chrono::Local::now()
            .with_timezone(&chrono::Local)
            .fixed_offset()
            .offset()
            .to_string();
        let value = format!("2026-10-25T14:03:00{local}");
        assert_eq!(updated_at_label(&value, false), "25 de out. de 2026, 14:03");
        assert_eq!(updated_at_label(&value, true), "Oct 25, 2026, 2:03 PM");
        assert_eq!(updated_at_label("not a date", false), "not a date");
    }

    #[test]
    fn the_computers_best_matches_come_first() {
        let result = |id: &str, at: &str| -> SessionSearchResult {
            serde_json::from_value(serde_json::json!({
                "sessionId": id, "workspaceId": "w", "projectId": "p",
                "threadTitle": id, "providerId": "codex",
                "createdAt": at, "updatedAt": at, "snippet": "",
            }))
            .unwrap()
        };
        let lists = || {
            vec![
                vec![result("mac-1", "2026-12-01"), result("mac-2", "2026-12-09")],
                vec![result("vps-1", "2026-12-05"), result("vps-2", "2026-12-02")],
            ]
        };
        let ids = |found: Vec<SessionSearchResult>| -> Vec<String> {
            found.into_iter().map(|found| found.session_id.0).collect()
        };
        assert_eq!(
            ids(joined(lists(), "frete")),
            ["vps-1", "mac-1", "mac-2", "vps-2"]
        );
        assert_eq!(
            ids(joined(lists(), " ")),
            ["mac-2", "vps-1", "vps-2", "mac-1"]
        );
    }

    #[test]
    fn searching_reads_the_database_directly() {
        let dir = tempfile::tempdir().unwrap();
        assert!(
            search(&dir.path().join("none.sqlite"), "x")
                .unwrap()
                .is_empty()
        );
        let path = dir.path().join("database.sqlite");
        drop(SqliteSessionRepo::open(&path).unwrap());
        assert!(search(&path, "").unwrap().is_empty());
        assert!(search(&path, "checkout").unwrap().is_empty());
    }
}
