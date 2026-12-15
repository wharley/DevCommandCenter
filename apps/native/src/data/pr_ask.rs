//! When the conversation of whoever asked for a task asks the person about
//! its pull request (Synara 2.3, `taskPullRequest.ts`): "Abrir PR de
//! <branch> em <projeto>?" once a task an agent opened ends a turn on its
//! own with work to send, and "Fazer merge do PR #N em <base>?" once that
//! pull request is open and no longer a draft. Pure decisions over what the
//! sidebar already read; nothing here pushes, opens or merges. Only within
//! an hour of the turn's end (or of the person asking again), never with a
//! turn at work, a merge or a conflict under way, never for the branch the
//! task's base is, and never when the task's delivery goes by itself
//! ("Entregar sem perguntar", which opens the pull request with no card).

use chrono::{DateTime, Utc};

/// A task that settled longer ago than this is history: no card asks.
pub const ASK_WINDOW_SECS: i64 = 60 * 60;

/// What the sidebar knows of a task an agent opened.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AskFacts {
    /// In its own worktree: one in the project's checkout is not sent.
    pub own_worktree: bool,
    pub turn_open: bool,
    /// Its last turn ended on its own: not stopped, failed or on a limit.
    pub completed: bool,
    pub ended_at: Option<DateTime<Utc>>,
    /// The person asked again after "Agora não": the hour no longer holds.
    pub asked_again: bool,
    /// Its agent delivers by itself where it was granted.
    pub delivers_itself: bool,
    pub base_branch: String,
    pub git: Option<GitFacts>,
    pub pr: Option<PrFacts>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct GitFacts {
    pub branch: String,
    pub has_remote: bool,
    /// A merge or a conflict under way: the person's to settle first.
    pub busy: bool,
    /// Local changes (committed by DCC with "Agora") or commits of its own.
    pub has_work: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PrFacts {
    pub number: u32,
    /// `open`, `merged` or `closed`, as the forge says it.
    pub state: Option<String>,
    pub draft: bool,
    pub head_branch: Option<String>,
    pub base_branch: Option<String>,
    pub url: Option<String>,
}

/// The question a task's card asks now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ask {
    Ship { branch: String },
    Merge { number: u32, base: String },
}

fn recent(facts: &AskFacts, now: DateTime<Utc>) -> bool {
    facts.asked_again
        || facts
            .ended_at
            .is_some_and(|ended| (now - ended).num_seconds() <= ASK_WINDOW_SECS)
}

/// Its pull request, when opened from the task's own branch.
pub fn own_request<'a>(facts: &'a AskFacts) -> Option<&'a PrFacts> {
    let branch = facts.git.as_ref().map(|git| git.branch.trim())?;
    facts.pr.as_ref().filter(|pr| {
        pr.head_branch
            .as_deref()
            .map(str::trim)
            .is_none_or(|head| head.is_empty() || head == branch)
    })
}

/// The question due now, if any.
pub fn ask_of(facts: &AskFacts, now: DateTime<Utc>) -> Option<Ask> {
    if !facts.own_worktree || facts.turn_open || !facts.completed || !recent(facts, now) {
        return None;
    }
    let git = facts.git.as_ref()?;
    if git.busy || !git.has_remote {
        return None;
    }
    match own_request(facts) {
        None => {
            let branch = git.branch.trim();
            (!facts.delivers_itself
                && git.has_work
                && !branch.is_empty()
                && branch != facts.base_branch.trim())
            .then(|| Ask::Ship {
                branch: branch.to_string(),
            })
        }
        Some(pr) => {
            let open = pr
                .state
                .as_deref()
                .is_some_and(|state| state.eq_ignore_ascii_case("open"));
            (open && !pr.draft).then(|| Ask::Merge {
                number: pr.number,
                base: pr
                    .base_branch
                    .clone()
                    .unwrap_or_else(|| facts.base_branch.clone()),
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts(minutes_ago: i64) -> AskFacts {
        AskFacts {
            own_worktree: true,
            completed: true,
            ended_at: Some(Utc::now() - chrono::Duration::minutes(minutes_ago)),
            base_branch: "main".into(),
            git: Some(GitFacts {
                branch: "dcc/cupom".into(),
                has_remote: true,
                has_work: true,
                busy: false,
            }),
            ..AskFacts::default()
        }
    }

    fn pr(state: &str, draft: bool) -> PrFacts {
        PrFacts {
            number: 214,
            state: Some(state.into()),
            draft,
            head_branch: Some("dcc/cupom".into()),
            base_branch: Some("main".into()),
            url: None,
        }
    }

    #[test]
    fn a_finished_task_with_work_asks_to_open_its_pull_request() {
        let ship = Some(Ask::Ship {
            branch: "dcc/cupom".into(),
        });
        assert_eq!(ask_of(&facts(5), Utc::now()), ship);
        // Past the hour it is history, unless the person asked again.
        assert_eq!(ask_of(&facts(90), Utc::now()), None);
        let again = AskFacts {
            asked_again: true,
            ..facts(90)
        };
        assert_eq!(ask_of(&again, Utc::now()), ship);
    }

    #[test]
    fn nothing_is_asked_where_a_push_would_be_wrong() {
        let cases: Vec<(&str, AskFacts)> = vec![
            (
                "stopped by the person",
                AskFacts {
                    completed: false,
                    ..facts(5)
                },
            ),
            (
                "a turn at work",
                AskFacts {
                    turn_open: true,
                    ..facts(5)
                },
            ),
            (
                "the project's checkout",
                AskFacts {
                    own_worktree: false,
                    ..facts(5)
                },
            ),
            (
                "delivered by itself",
                AskFacts {
                    delivers_itself: true,
                    ..facts(5)
                },
            ),
            (
                "the base branch",
                AskFacts {
                    base_branch: "dcc/cupom".into(),
                    ..facts(5)
                },
            ),
        ];
        for (why, case) in cases {
            assert_eq!(ask_of(&case, Utc::now()), None, "{why}");
        }
        for change in [
            |git: &mut GitFacts| git.has_remote = false,
            |git: &mut GitFacts| git.busy = true,
            |git: &mut GitFacts| git.has_work = false,
        ] {
            let mut case = facts(5);
            change(case.git.as_mut().unwrap());
            assert_eq!(ask_of(&case, Utc::now()), None);
        }
    }

    #[test]
    fn an_open_ready_pull_request_asks_for_its_merge() {
        let mut case = facts(5);
        case.pr = Some(pr("OPEN", false));
        let merge = Some(Ask::Merge {
            number: 214,
            base: "main".into(),
        });
        assert_eq!(ask_of(&case, Utc::now()), merge);
        // Even when delivery went by itself: only the merge waits on a click.
        case.delivers_itself = true;
        assert_eq!(ask_of(&case, Utc::now()), merge);
        case.pr = Some(pr("OPEN", true));
        assert_eq!(ask_of(&case, Utc::now()), None, "a draft");
        case.pr = Some(pr("MERGED", false));
        assert_eq!(ask_of(&case, Utc::now()), None);
        // Another branch's pull request is not the task's.
        let mut other = pr("OPEN", false);
        other.head_branch = Some("dcc/outra".into());
        case.pr = Some(other);
        case.delivers_itself = false;
        assert!(matches!(ask_of(&case, Utc::now()), Some(Ask::Ship { .. })));
    }
}
