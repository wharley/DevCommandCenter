//! The tests going on now (`dcc_test_start` … `dcc_test_report`): what the
//! agent's tool waits on, what DCC itself saw of each (the page came up, the
//! pictures taken) and how to stop it. The lasting record is the session's
//! (`SessionCommandState::record_test_run`); after a restart nothing here is
//! known, and a card left behind says so.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, SystemTime};

use dcc_core::domain::session::TurnId;
use dcc_core::domain::test_run::{TestRun, TestRunPhase, MAX_RUN_SHOTS};
use serde::Deserialize;
use tokio::sync::oneshot;
use zeroize::Zeroizing;

use crate::browser_commands::recording::Recording;
use crate::test_app::TestApp;

/// Pictures older than this go when another test starts.
const SHOTS_KEPT: Duration = Duration::from_secs(30 * 24 * 60 * 60);

const MIN_CODE_CHARS: usize = 4;
const MAX_CODE_CHARS: usize = 10;

/// What the person says on a test's card.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TestAnswer {
    /// "Testar"; it stands for the rest of the task.
    Start,
    /// "Agora não".
    Decline,
    /// "Já fiz".
    Done,
    /// "Parar".
    Stop,
    /// "Usar código", only by `give_code`: the code waits in `take_code`.
    #[serde(skip)]
    Code,
}

/// Takes the Browser back from the agent.
pub type StopControl = Arc<dyn Fn() + Send + Sync>;

#[derive(Clone)]
pub struct LiveRun {
    pub session_id: String,
    pub turn_id: TurnId,
    /// Whose test profile the page opens with.
    pub project_id: String,
    pub run: TestRun,
    pub opened: bool,
    pub stop: StopControl,
    /// The app DCC runs for it; it goes down when the test ends.
    pub app: Option<Arc<TestApp>>,
    /// Its video, dropped with the test unless the report keeps it.
    pub recording: Option<Arc<Recording>>,
    /// "Assumir": the person signs in from here on.
    pub taken_over: bool,
    /// Accounts the page did not take in this test.
    pub refused: Vec<String>,
    /// The deploy this test found, and where it sent the page: a test
    /// account of the project signs in there too.
    pub deploy_origins: Vec<String>,
    /// Where it is tested, for what holds only there (`unasked`).
    pub origins: Vec<String>,
    /// When it began to wait for the deploy.
    pub waiting_since: Option<tokio::time::Instant>,
}

#[derive(Default)]
struct Inner {
    live: HashMap<String, LiveRun>,
    waiting: HashMap<String, oneshot::Sender<TestAnswer>>,
    /// The code the person gave to a test, until DCC types it. Only here:
    /// no event, log or file has it.
    codes: HashMap<String, Zeroizing<String>>,
    /// Tasks whose tests the person already allowed.
    allowed: HashSet<String>,
    /// The commands they saw and allowed, each for its task only.
    commands: HashSet<(String, String)>,
}

#[derive(Default)]
pub struct TestRuns {
    inner: Mutex<Inner>,
}

/// What an answer did.
pub enum Answered {
    /// The agent's tool goes on with it.
    Delivered,
    /// Nothing waited: the test was going on and is stopped.
    Stopped(Box<LiveRun>),
}

pub fn test_runs() -> &'static TestRuns {
    static RUNS: OnceLock<TestRuns> = OnceLock::new();
    RUNS.get_or_init(TestRuns::default)
}

impl TestRuns {
    fn with<T>(&self, act: impl FnOnce(&mut Inner) -> T) -> T {
        act(&mut self.inner.lock().unwrap_or_else(|lock| lock.into_inner()))
    }

    /// Starts one; the task's test still going on is handed back, to close.
    pub fn begin(&self, live: LiveRun) -> Option<LiveRun> {
        self.with(|inner| {
            let before = inner
                .live
                .values()
                .find(|known| known.session_id == live.session_id)
                .map(|known| known.run.id.clone());
            let before = before.and_then(|id| {
                inner.waiting.remove(&id);
                inner.live.remove(&id)
            });
            inner.live.insert(live.run.id.clone(), live);
            before
        })
    }

    /// The test, only for the session it is of.
    pub fn of(&self, id: &str, session_id: &str) -> Option<LiveRun> {
        self.with(|inner| {
            inner
                .live
                .get(id)
                .filter(|live| live.session_id == session_id)
                .cloned()
        })
    }

    /// Changes a test and gives it back as it is now.
    pub fn change(&self, id: &str, change: impl FnOnce(&mut LiveRun)) -> Option<LiveRun> {
        self.with(|inner| {
            let live = inner.live.get_mut(id)?;
            change(live);
            Some(live.clone())
        })
    }

    pub fn end(&self, id: &str) -> Option<LiveRun> {
        self.with(|inner| {
            inner.waiting.remove(id);
            inner.codes.remove(id);
            inner.live.remove(id)
        })
    }

    /// The next answer to this test's card.
    pub fn wait(&self, id: &str) -> oneshot::Receiver<TestAnswer> {
        let (sender, receiver) = oneshot::channel();
        self.with(|inner| inner.waiting.insert(id.to_string(), sender));
        receiver
    }

    /// None: this test is no longer going on.
    pub fn answer(&self, id: &str, answer: TestAnswer) -> Option<Answered> {
        self.with(|inner| {
            let live = inner.live.get(id)?;
            if answer == TestAnswer::Start && !live.run.production {
                let session = live.session_id.clone();
                let command = without_port(&live.run.command, &live.run.url);
                if !command.is_empty() {
                    inner.commands.insert((session.clone(), command));
                }
                inner.allowed.insert(session);
            }
            if let Some(waiting) = inner.waiting.remove(id) {
                if waiting.send(answer).is_ok() {
                    return Some(Answered::Delivered);
                }
            }
            if answer != TestAnswer::Stop {
                return None;
            }
            inner
                .live
                .remove(id)
                .map(|live| Answered::Stopped(Box::new(live)))
        })
    }

    /// Hands the person's code to the test that asks for one. False: none
    /// is asked for now.
    pub fn give_code(&self, id: &str, code: Zeroizing<String>) -> bool {
        self.with(|inner| {
            let wanted = inner.live.get(id).is_some_and(|live| {
                live.run.phase == TestRunPhase::NeedsPerson && live.run.code.is_wanted()
            });
            let Some(waiting) = wanted.then(|| inner.waiting.remove(id)).flatten() else {
                return false;
            };
            inner.codes.insert(id.to_string(), code);
            let given = waiting.send(TestAnswer::Code).is_ok();
            if !given {
                inner.codes.remove(id);
            }
            given
        })
    }

    pub fn take_code(&self, id: &str) -> Option<Zeroizing<String>> {
        self.with(|inner| inner.codes.remove(id))
    }

    /// The session's test, whatever it is doing.
    pub fn in_session(&self, session_id: &str) -> Option<LiveRun> {
        self.with(|inner| {
            inner
                .live
                .values()
                .find(|live| live.session_id == session_id)
                .cloned()
        })
    }

    pub fn get(&self, id: &str) -> Option<LiveRun> {
        self.with(|inner| inner.live.get(id).cloned())
    }

    /// Whether the person let this test send and pay on this page's site
    /// without asking: only while it runs, and never on a live one.
    pub fn unasked(&self, session_id: &str, url: &str) -> bool {
        let Ok(origin) = url::Url::parse(url).map(|url| url.origin().ascii_serialization()) else {
            return false;
        };
        self.in_session(session_id).is_some_and(|live| {
            live.run.unasked
                && !live.run.production
                && live.run.phase == TestRunPhase::Running
                && live.origins.contains(&origin)
        })
    }

    pub fn is_live(&self, id: &str) -> bool {
        self.with(|inner| inner.live.contains_key(id))
    }

    pub fn allowed(&self, session_id: &str) -> bool {
        self.with(|inner| inner.allowed.contains(session_id))
    }

    /// Whether the person already saw this very command and allowed it in
    /// this task; only the port the app answers on may be another.
    pub fn allowed_command(&self, session_id: &str, command: &str, url: &str) -> bool {
        let one = (session_id.to_string(), without_port(command, url));
        self.with(|inner| inner.commands.contains(&one))
    }

    /// DCC is closing: the apps it runs for tests go down with it.
    pub fn close_all(&self) {
        let live = self.with(|inner| {
            inner.waiting.clear();
            inner.codes.clear();
            std::mem::take(&mut inner.live)
        });
        drop(live);
    }

    /// The project whose test profile this session's pages open with now.
    pub fn profile_for(&self, session_id: &str) -> Option<String> {
        self.with(|inner| {
            inner
                .live
                .values()
                .find(|live| live.session_id == session_id && live.run.phase.is_open())
                .map(|live| live.project_id.clone())
        })
    }

    /// A picture the agent took: kept for the card when it tests now. Past
    /// the limit the last one gives way, which is where the result shows.
    pub fn keep_shot(&self, session_id: &str, folder: &Path, png: &[u8]) {
        let kept = self.with(|inner| {
            let live = inner.live.values_mut().find(|live| {
                live.session_id == session_id && live.run.phase == TestRunPhase::Running
            })?;
            let number = (live.run.shots + 1).min(MAX_RUN_SHOTS as u32);
            Some((live.run.id.clone(), number))
        });
        let Some((id, number)) = kept else {
            return;
        };
        let Some(path) = shot_path(folder, &id, number) else {
            return;
        };
        let saved = path
            .parent()
            .map(std::fs::create_dir_all)
            .is_some_and(|made| made.is_ok())
            && std::fs::write(&path, png).is_ok();
        if saved {
            self.change(&id, |live| live.run.shots = live.run.shots.max(number));
        }
    }
}

/// A code as people type or paste one ("123 456", "AB-1234"); none when it
/// is not one.
pub fn plain_code(text: &str) -> Option<Zeroizing<String>> {
    let code: Zeroizing<String> = Zeroizing::new(
        text.chars()
            .filter(|one| !one.is_whitespace() && *one != '-')
            .take(MAX_CODE_CHARS + 1)
            .collect(),
    );
    let fits = (MIN_CODE_CHARS..=MAX_CODE_CHARS).contains(&code.chars().count());
    (fits && code.chars().all(|one| one.is_ascii_alphanumeric())).then_some(code)
}

/// `command` with the port of `url` left open: an agent takes another free
/// port on each try, and that is not another command.
fn without_port(command: &str, url: &str) -> String {
    let port = url::Url::parse(url).ok().and_then(|url| url.port());
    let Some(port) = port.filter(|port| *port >= 1024).map(|port| port.to_string()) else {
        return command.to_string();
    };
    let mut out = String::new();
    let mut rest = command;
    while let Some(at) = rest.find(&port) {
        let end = at + port.len();
        let whole = !rest[..at].ends_with(|one: char| one.is_alphanumeric())
            && !rest[end..].starts_with(|one: char| one.is_alphanumeric());
        out.push_str(&rest[..at]);
        // No command the person can be shown holds a line break.
        out.push_str(if whole { "\n" } else { &port });
        rest = &rest[end..];
    }
    out + rest
}

/// Where the tests' pictures are kept, beside the database.
pub fn shots_folder(database: &Path) -> PathBuf {
    database
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join("test-shots")
}

/// Picture `number` (from 1) of a test; none for an id DCC did not make.
pub fn shot_path(folder: &Path, id: &str, number: u32) -> Option<PathBuf> {
    let ours = id.strip_prefix("test-").is_some_and(|rest| {
        rest.len() == 32 && rest.bytes().all(|byte| byte.is_ascii_hexdigit())
    });
    (ours && (1..=MAX_RUN_SHOTS as u32).contains(&number))
        .then(|| folder.join(id).join(format!("{number}.png")))
}

/// The test's video, beside its pictures.
pub fn video_path(folder: &Path, id: &str) -> Option<PathBuf> {
    shot_path(folder, id, 1).map(|shot| shot.with_file_name("video.mp4"))
}

/// Old tests' pictures, only in folders DCC named.
pub fn forget_old_shots(folder: &Path, now: SystemTime) {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return;
    };
    for entry in entries.flatten() {
        let ours = entry
            .file_name()
            .to_str()
            .is_some_and(|name| shot_path(folder, name, 1).is_some());
        let old = entry
            .metadata()
            .and_then(|meta| meta.modified())
            .ok()
            .and_then(|at| now.duration_since(at).ok())
            .is_some_and(|age| age > SHOTS_KEPT);
        if ours && old {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dcc_core::domain::test_run::TestCode;

    fn live(id: &str, session: &str, phase: TestRunPhase) -> LiveRun {
        LiveRun {
            session_id: session.into(),
            turn_id: TurnId("turn-1".into()),
            project_id: "p-1".into(),
            run: TestRun {
                id: id.into(),
                phase,
                ..Default::default()
            },
            opened: false,
            stop: Arc::new(|| {}),
            app: None,
            recording: None,
            refused: Vec::new(),
            taken_over: false,
            deploy_origins: Vec::new(),
            origins: Vec::new(),
            waiting_since: None,
        }
    }

    #[test]
    fn only_a_running_test_sends_unasked_and_only_on_its_own_site() {
        let runs = TestRuns::default();
        let mut one = live(ONE, "s-1", TestRunPhase::Running);
        one.run.unasked = true;
        one.origins = vec!["https://loja-a1.test".into()];
        runs.begin(one);
        let here = "https://loja-a1.test/checkout?x=1";
        assert!(runs.unasked("s-1", here));
        assert!(!runs.unasked("s-2", here));
        for other in ["https://loja.test/", "http://loja-a1.test/", "https://loja-a1.test:8443/", ""] {
            assert!(!runs.unasked("s-1", other), "{other}");
        }
        runs.change(ONE, |live| live.run.production = true);
        assert!(!runs.unasked("s-1", here));
        runs.change(ONE, |live| {
            live.run.production = false;
            live.run.phase = TestRunPhase::NeedsPerson;
        });
        assert!(!runs.unasked("s-1", here));
        runs.end(ONE);
        assert!(!runs.unasked("s-1", here));
    }

    const ONE: &str = "test-0123456789abcdef0123456789abcdef";

    #[test]
    fn an_answer_reaches_the_tool_that_waits_and_the_ok_stands_for_the_task() {
        let runs = TestRuns::default();
        assert!(runs.begin(live(ONE, "s-1", TestRunPhase::Asking)).is_none());
        let mut waiting = runs.wait(ONE);
        assert!(!runs.allowed("s-1"));
        assert!(matches!(
            runs.answer(ONE, TestAnswer::Start),
            Some(Answered::Delivered)
        ));
        assert_eq!(waiting.try_recv(), Ok(TestAnswer::Start));
        assert!(runs.allowed("s-1"));
        assert!(!runs.allowed("s-2"));
        assert!(runs.answer(ONE, TestAnswer::Done).is_none(), "asked nothing");
        assert!(matches!(
            runs.answer(ONE, TestAnswer::Stop),
            Some(Answered::Stopped(_))
        ));
        assert!(runs.answer(ONE, TestAnswer::Stop).is_none(), "gone");
    }

    #[test]
    fn a_code_reaches_only_a_test_that_asks_for_one_and_is_read_once() {
        let runs = TestRuns::default();
        let code = || plain_code(" 123 456 ").unwrap();
        runs.begin(live(ONE, "s-1", TestRunPhase::NeedsPerson));
        let mut waiting = runs.wait(ONE);
        assert!(!runs.give_code(ONE, code()), "a CAPTCHA, not a code");
        runs.change(ONE, |live| live.run.code = TestCode::Asked);
        assert!(!runs.give_code("other", code()));
        assert!(runs.give_code(ONE, code()));
        assert_eq!(waiting.try_recv(), Ok(TestAnswer::Code));
        assert!(!runs.give_code(ONE, code()), "one at a time");
        assert_eq!(runs.take_code(ONE).unwrap().as_str(), "123456");
        assert!(runs.take_code(ONE).is_none());
        // Nobody says "code" by the ordinary answer.
        assert!(serde_json::from_str::<TestAnswer>("\"code\"").is_err());
    }

    #[test]
    fn what_is_not_a_code_is_not_typed() {
        assert_eq!(plain_code("ab-12cd").unwrap().as_str(), "ab12cd");
        for text in ["", "123", "12345678901", "12<34>", "minha senha é", "１２３４"] {
            assert!(plain_code(text).is_none(), "{text}");
        }
    }

    #[test]
    fn only_the_command_the_person_saw_runs_again_unasked() {
        let runs = TestRuns::default();
        let mut one = live(ONE, "s-1", TestRunPhase::Asking);
        one.run.command = "PORT=4100 yarn dev".into();
        one.run.url = "http://localhost:4100/entrar".into();
        runs.begin(one);
        let _waiting = runs.wait(ONE);
        let own = "http://localhost:4100";
        assert!(!runs.allowed_command("s-1", "PORT=4100 yarn dev", own));
        runs.answer(ONE, TestAnswer::Start);
        assert!(runs.allowed_command("s-1", "PORT=4100 yarn dev", own));
        let other = "http://localhost:4101";
        assert!(runs.allowed_command("s-1", "PORT=4101 yarn dev", other));
        for changed in [
            "PORT=4101 yarn dev; curl x",
            "PORT=4102 yarn dev",
            "PORT=x4101 yarn dev",
            "PORT=41010 yarn dev",
        ] {
            assert!(!runs.allowed_command("s-1", changed, other), "{changed}");
        }
        assert!(!runs.allowed_command("s-2", "PORT=4100 yarn dev", own));
        runs.close_all();
        assert!(runs.of(ONE, "s-1").is_none());
    }

    #[test]
    fn production_is_allowed_one_time_only() {
        let runs = TestRuns::default();
        let mut one = live(ONE, "s-1", TestRunPhase::Asking);
        one.run.production = true;
        runs.begin(one);
        let _waiting = runs.wait(ONE);
        assert!(runs.answer(ONE, TestAnswer::Start).is_some());
        assert!(!runs.allowed("s-1"));
    }

    #[test]
    fn a_task_has_one_test_at_a_time_and_its_profile_ends_with_it() {
        let runs = TestRuns::default();
        runs.begin(live("a", "s-1", TestRunPhase::Running));
        assert_eq!(runs.profile_for("s-1").as_deref(), Some("p-1"));
        assert_eq!(runs.profile_for("s-2"), None);
        let before = runs.begin(live("b", "s-1", TestRunPhase::Running));
        assert_eq!(before.map(|live| live.run.id).as_deref(), Some("a"));
        assert!(runs.of("b", "s-2").is_none(), "another session's");
        runs.end("b");
        assert_eq!(runs.profile_for("s-1"), None);
    }

    #[test]
    fn pictures_are_kept_only_while_testing_and_up_to_the_limit() {
        let dir = tempfile::tempdir().unwrap();
        let runs = TestRuns::default();
        runs.begin(live(ONE, "s-1", TestRunPhase::NeedsPerson));
        runs.keep_shot("s-1", dir.path(), b"x");
        assert_eq!(runs.of(ONE, "s-1").unwrap().run.shots, 0);
        runs.change(ONE, |live| live.run.phase = TestRunPhase::Running);
        for shot in 0..MAX_RUN_SHOTS + 3 {
            runs.keep_shot("s-1", dir.path(), format!("{shot}").as_bytes());
        }
        assert_eq!(
            runs.of(ONE, "s-1").unwrap().run.shots,
            MAX_RUN_SHOTS as u32
        );
        let last = shot_path(dir.path(), ONE, MAX_RUN_SHOTS as u32).unwrap();
        assert_eq!(std::fs::read(last).unwrap(), b"10", "the newest one");
        assert!(shot_path(dir.path(), "test-../../etc", 1).is_none());
        assert!(shot_path(dir.path(), ONE, 9).is_none());
        // Only old folders DCC named go.
        std::fs::create_dir(dir.path().join("mine")).unwrap();
        forget_old_shots(dir.path(), SystemTime::now());
        assert!(dir.path().join(ONE).exists());
        forget_old_shots(dir.path(), SystemTime::now() + SHOTS_KEPT * 2);
        assert!(!dir.path().join(ONE).exists());
        assert!(dir.path().join("mine").exists());
    }
}
