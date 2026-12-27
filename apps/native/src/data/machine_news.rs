//! What a machine did by itself while nobody looked (`TeamCare::notices`,
//! and its reviews that ended), told on this computer once, as its own
//! agents' would be: a task delivered or that could not be, a review ready
//! or sent. What was told is kept by time in `machine-news.json`; the first
//! reading of a machine tells nothing old.

use std::collections::BTreeMap;
use std::path::PathBuf;

use dcc_server::agent_notices::{AgentNotice, NoticeKind};
use dcc_server::agent_reviews::{AgentReview, ReviewStatus};
use dcc_server::team_care::TeamCare;
use gpui::{App, Global};

use super::agent_auto_send::InWords;
use super::machine_reviews::{label, told_as};
use super::machine_team::MachineTeam;
use super::time::parse_ms;
use crate::i18n::{Args, Translate};
use crate::ui::Toaster;

/// The latest told of each machine, in milliseconds.
#[derive(Default)]
struct Told {
    path: Option<PathBuf>,
    until: BTreeMap<String, i64>,
}

impl Global for Told {}

impl Told {
    fn load(path: PathBuf) -> Self {
        let until = std::fs::read(&path)
            .ok()
            .and_then(|raw| serde_json::from_slice(&raw).ok())
            .unwrap_or_default();
        Self {
            path: Some(path),
            until,
        }
    }

    /// What of `care` was not told yet, oldest first, and marks it told.
    fn take(&mut self, machine: &str, care: &TeamCare) -> Vec<News> {
        let known = self.until.get(machine).copied();
        let notices = care.notices.iter().cloned().map(News::Notice);
        let reviews = care
            .reviews
            .iter()
            .filter(|review| review.status != ReviewStatus::Running && !review.seen)
            .cloned()
            .map(News::Review);
        let mut news: Vec<(i64, News)> = notices
            .chain(reviews)
            .filter_map(|news| Some((news.at()?, news)))
            .filter(|(at, _)| known.is_none_or(|known| *at > known))
            .collect();
        news.sort_by_key(|(at, _)| *at);
        let latest = news.last().map_or(known.unwrap_or(0), |(at, _)| *at);
        if known != Some(latest) {
            self.until.insert(machine.to_string(), latest);
            self.save();
        }
        if known.is_none() {
            return Vec::new();
        }
        news.into_iter().map(|(_, news)| news).collect()
    }

    fn save(&self) {
        let Some(path) = &self.path else {
            return;
        };
        if let Ok(raw) = serde_json::to_vec(&self.until)
            && let Err(error) = std::fs::write(path, raw)
        {
            eprintln!("[dcc-native] {} not written: {error}", path.display());
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
enum News {
    Notice(AgentNotice),
    Review(AgentReview),
}

impl News {
    fn at(&self) -> Option<i64> {
        match self {
            Self::Notice(notice) => parse_ms(&notice.at),
            Self::Review(review) => parse_ms(review.finished_at.as_deref()?),
        }
    }
}

/// Title, body and whether it waits for the person.
fn words(news: &News, team: &MachineTeam, cx: &App) -> (String, String, bool) {
    match news {
        News::Notice(notice) => {
            let args = Args::default()
                .with("agent", notice.agent.clone())
                .with("task", notice.task.clone());
            let said = |key: &str, args: &Args| cx.t_with(key, args).to_string();
            let place = team.name.clone();
            match &notice.kind {
                NoticeKind::Opened => (said("agents.autoSend.deliver.opened", &args), place, false),
                NoticeKind::Pushed => (said("agents.autoSend.deliver.pushed", &args), place, false),
                NoticeKind::NotDelivered { error } => {
                    let args = args.with("error", error.clone());
                    (said("agents.autoSend.deliver.failed", &args), place, true)
                }
                NoticeKind::RulesMissed { rules } => {
                    let args = args.with("rules", rules.join(", "));
                    (
                        said("skills.rules.notice.still", &args),
                        cx.t("skills.rules.notice.stillBody").to_string(),
                        true,
                    )
                }
            }
        }
        News::Review(review) => {
            let agent = team
                .agents
                .iter()
                .flatten()
                .find(|agent| agent.id == review.agent_id)
                .map(|agent| agent.name.clone())
                .unwrap_or_default();
            let label = label(review);
            let args = Args::default()
                .with("agent", agent)
                .with("task", label.clone());
            if let Some(sent) = &review.sent {
                let title = cx.t_with("agents.room.card.reviewSent", &args);
                return (title.to_string(), sent.words(cx), false);
            }
            if let Some(why) = &review.not_sent {
                let args = args.with("error", why.words(cx));
                let title = cx.t_with("agents.autoSend.failed", &args).to_string();
                return (title, team.name.clone(), true);
            }
            let key = |what: &str| format!("agents.triggers.{}.{what}", told_as(review).id());
            let (title, what) = if review.status == ReviewStatus::Failed {
                ("agents.room.card.reviewFailed".to_string(), key("failed"))
            } else {
                ("agents.room.card.reviewed".to_string(), key("ready"))
            };
            let body = format!("{label} · {}", cx.t(&what));
            (cx.t_with(&title, &args).to_string(), body, false)
        }
    }
}

/// Tells what the machines did since the last reading.
pub fn sync(teams: &[MachineTeam], cx: &mut App) {
    if teams.iter().all(|team| team.care.is_none()) {
        return;
    }
    if cx.try_global::<Told>().is_none() {
        let told = if cfg!(test) {
            Told::default()
        } else {
            Told::load(crate::prefs::native_file("machine-news.json"))
        };
        cx.set_global(told);
    }
    for team in teams {
        // An older one tells nothing.
        let Some(care) = team.care.as_ref().filter(|care| care.works_alone) else {
            continue;
        };
        for news in cx.global_mut::<Told>().take(&team.machine, care) {
            let (title, body, waits) = words(&news, team, cx);
            crate::ui::attention::notify_away(&title, &body);
            if waits {
                Toaster::warning(title, cx);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::TestAppContext;

    fn notice(at: &str, kind: NoticeKind) -> AgentNotice {
        AgentNotice {
            at: at.into(),
            task_id: "t".into(),
            task: "Cupom".into(),
            agent: "Dev".into(),
            kind,
        }
    }

    fn care(notices: Vec<AgentNotice>) -> TeamCare {
        TeamCare {
            works_alone: true,
            notices,
            ..TeamCare::default()
        }
    }

    #[test]
    fn each_is_told_once_and_the_first_reading_tells_nothing_old() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("news.json");
        let old = notice("2026-12-27T10:00:00Z", NoticeKind::Opened);
        let new = notice("2026-12-27T11:00:00Z", NoticeKind::Pushed);
        let mut told = Told::load(path.clone());
        assert!(told.take("vps", &care(vec![old.clone()])).is_empty());
        // The app opens again: it knows where it was.
        let mut told = Told::load(path);
        let all = care(vec![old, new.clone()]);
        assert_eq!(told.take("vps", &all), [News::Notice(new)]);
        assert!(told.take("vps", &all).is_empty());
        // A machine with nothing yet: its first one is told.
        assert!(told.take("casa", &care(Vec::new())).is_empty());
        assert_eq!(told.take("casa", &all).len(), 2);
    }

    #[gpui::test]
    fn what_waits_for_the_person_says_why(cx: &mut TestAppContext) {
        cx.update(|cx| {
            crate::i18n::I18n::init(crate::i18n::Locale::PtBr, cx);
            let team = MachineTeam {
                name: "VPS Exemplo".into(),
                ..MachineTeam::default()
            };
            let failed = NoticeKind::NotDelivered {
                error: "branch atrás".into(),
            };
            let news = News::Notice(notice("2026-12-27T10:00:00Z", failed));
            let (title, body, waits) = words(&news, &team, cx);
            assert!(title.contains("Cupom") && title.contains("branch atrás"));
            assert_eq!(body, "VPS Exemplo");
            assert!(waits);
        });
    }
}
