//! An agent's profile, "Como está indo": its last days, one bar each, split
//! into the turns it worked through alone, the turns it did on a task (what
//! it delivered) and the turns that stopped on the person (a question or an
//! approval). Read from the turns its sessions finished, with no model.

use std::collections::HashSet;

use chrono::{DateTime, Local, NaiveDate};

/// The days a profile shows.
pub const PROFILE_DAYS: usize = 14;

/// One finished turn of the agent, as the profile counts it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfileTurn {
    pub session_id: String,
    pub turn_id: String,
    /// When it finished (RFC 3339).
    pub finished_at: String,
    /// It ran in a task, not in the agent's own conversation.
    pub in_task: bool,
}

/// A turn that asked the person something (`session_id`, `turn_id`).
pub type AskedTurn = (String, String);

/// One day's bar.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ProfileDay {
    pub alone: u32,
    pub delivered: u32,
    pub needed_you: u32,
}

impl ProfileDay {
    pub fn total(&self) -> u32 {
        self.alone + self.delivered + self.needed_you
    }
}

/// The last `days` days up to `today` (local), oldest first. A turn that
/// asked the person counts there only; otherwise a task's turn is
/// delivered and the rest worked alone.
pub fn profile_days(
    turns: &[ProfileTurn],
    asked: &[AskedTurn],
    today: NaiveDate,
    days: usize,
) -> Vec<ProfileDay> {
    let asked: HashSet<(&str, &str)> = asked
        .iter()
        .map(|(session, turn)| (session.as_str(), turn.as_str()))
        .collect();
    let mut bars = vec![ProfileDay::default(); days];
    for turn in turns {
        let Ok(at) = DateTime::parse_from_rfc3339(&turn.finished_at) else {
            continue;
        };
        let day = at.with_timezone(&Local).date_naive();
        let back = (today - day).num_days();
        if back < 0 || back as usize >= days {
            continue;
        }
        let bar = &mut bars[days - 1 - back as usize];
        if asked.contains(&(turn.session_id.as_str(), turn.turn_id.as_str())) {
            bar.needed_you += 1;
        } else if turn.in_task {
            bar.delivered += 1;
        } else {
            bar.alone += 1;
        }
    }
    bars
}

/// The first day `profile_days` covers, at local midnight (RFC 3339), for
/// the read.
pub fn profile_since(today: NaiveDate, days: usize) -> String {
    let first = today - chrono::Days::new(days.saturating_sub(1) as u64);
    first
        .and_hms_opt(0, 0, 0)
        .and_then(|at| at.and_local_timezone(Local).earliest())
        .map(|at| at.to_rfc3339())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn turn(session: &str, id: &str, at: &str, in_task: bool) -> ProfileTurn {
        ProfileTurn {
            session_id: session.into(),
            turn_id: id.into(),
            finished_at: at.into(),
            in_task,
        }
    }

    fn local(day: NaiveDate, hour: u32) -> String {
        day.and_hms_opt(hour, 0, 0)
            .unwrap()
            .and_local_timezone(Local)
            .earliest()
            .unwrap()
            .to_rfc3339()
    }

    #[test]
    fn each_turn_lands_on_its_local_day_in_one_part() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 11).unwrap();
        let yesterday = NaiveDate::from_ymd_opt(2026, 12, 10).unwrap();
        let turns = [
            turn("home", "t1", &local(today, 9), false),
            turn("task", "t2", &local(today, 10), true),
            turn("task", "t3", &local(today, 11), true),
            turn("home", "t4", &local(yesterday, 23), false),
            // Older than the bars: left out.
            turn(
                "home",
                "t5",
                &local(today - chrono::Days::new(20), 9),
                false,
            ),
            turn("home", "bad", "not a date", false),
        ];
        let asked = [("task".to_string(), "t3".to_string())];
        let bars = profile_days(&turns, &asked, today, PROFILE_DAYS);
        assert_eq!(bars.len(), PROFILE_DAYS);
        assert_eq!(
            bars[PROFILE_DAYS - 1],
            ProfileDay {
                alone: 1,
                delivered: 1,
                needed_you: 1
            }
        );
        assert_eq!(bars[PROFILE_DAYS - 2].alone, 1);
        assert_eq!(bars.iter().map(ProfileDay::total).sum::<u32>(), 4);
    }

    #[test]
    fn the_read_starts_at_the_first_days_midnight() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 11).unwrap();
        let since = profile_since(today, PROFILE_DAYS);
        let at = DateTime::parse_from_rfc3339(&since).unwrap();
        assert_eq!(
            at.with_timezone(&Local).date_naive(),
            NaiveDate::from_ymd_opt(2026, 11, 28).unwrap()
        );
    }
}
