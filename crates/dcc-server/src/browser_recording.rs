//! The video of a test: DCC's Browser in the app records its own page (its
//! frames, not the screen, so no permission is asked) from when the test's
//! page opens to its report. It stops while DCC signs an account in and
//! while the person acts on the page. A machine's browser records too
//! (`machine_browser_host::recording`): the video stays where the pictures are.

use super::page_ops::acting_page;
use super::*;

/// What a Browser that records nothing answers.
pub const NOT_HERE: &str = "this Browser does not record";
/// Writing what is left of a long test; a machine makes all of it then.
const FINISH_WAIT: Duration = Duration::from_secs(90);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecordStep {
    Start,
    Pause,
    Resume,
    /// Keeps it; answers `{ "seconds": n }`.
    Finish,
    /// The test ended with no result: nothing is kept.
    Discard,
}

/// A test being recorded; dropped without `finish`, nothing is kept.
#[derive(Debug)]
pub struct Recording {
    token: u64,
    test: String,
    over: std::sync::atomic::AtomicBool,
}

async fn asked(token: u64, test: &str, step: RecordStep, wait: Duration) -> Result<Option<String>, String> {
    let op = dcc_http::BridgeOpKind::Record {
        test: test.to_string(),
        step,
    };
    let receiver = dcc_http::native_browser_bridge().request(token, op)?;
    match timeout(wait, receiver).await {
        Ok(Ok(reply)) if reply.ok => Ok(reply.raw),
        Ok(Ok(reply)) => Err(reply.error.unwrap_or_default()),
        _ => Err("the Browser did not answer".to_string()),
    }
}

impl Recording {
    /// `None` where nothing records.
    pub async fn start(
        state: &BrowserPage,
        sessions: &SessionCommandState,
        workspace_id: &str,
        session_id: &str,
        test: &str,
    ) -> Result<Option<Self>, String> {
        let (token, _) = acting_page(state, sessions, workspace_id, session_id).await?;
        match asked(token, test, RecordStep::Start, Duration::from_secs(3)).await {
            Ok(_) => Ok(Some(Self {
                token,
                test: test.to_string(),
                over: Default::default(),
            })),
            Err(error) if error == NOT_HERE => Ok(None),
            Err(error) => Err(error),
        }
    }

    fn tell(&self, step: RecordStep) {
        let op = dcc_http::BridgeOpKind::Record {
            test: self.test.clone(),
            step,
        };
        let _ = dcc_http::native_browser_bridge().fire(self.token, op);
    }

    /// The person acts on the page, or the agent is back on it.
    pub fn hold(&self, on: bool) {
        self.tell(if on { RecordStep::Pause } else { RecordStep::Resume });
    }

    /// How many seconds were kept.
    pub async fn finish(&self) -> Result<u32, String> {
        #[derive(Deserialize)]
        struct Kept {
            seconds: u32,
        }
        self.over.store(true, std::sync::atomic::Ordering::Relaxed);
        let raw = asked(self.token, &self.test, RecordStep::Finish, FINISH_WAIT).await?;
        raw.and_then(|raw| serde_json::from_str::<Kept>(&raw).ok())
            .map(|kept| kept.seconds)
            .ok_or_else(|| "the Browser kept no video".to_string())
    }
}

impl Drop for Recording {
    fn drop(&mut self) {
        if !*self.over.get_mut() {
            self.tell(RecordStep::Discard);
        }
    }
}
