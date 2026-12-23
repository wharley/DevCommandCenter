//! The files this computer's prompts name, on their way to a task's machine
//! (`docs/mockups/arquivos-grandes-na-maquina.html`, local). The composer
//! says which ones the moment they are attached, so most are there before
//! the message; `machine_attachments` waits for whatever is left and names
//! the machine's copies in the prompt.
//!
//! - `POST /api/v1/machines/:id/files` `{paths}`: starts the ones not on
//!   their way and says how each is going. The app asks again to follow.
//! - `POST /api/v1/machines/:id/files/cancel` `{path}`: gave up on one.
//!
//! A lost connection never starts a file over: it goes on from what the
//! machine has (`crate::uploads`).

use std::collections::{BTreeMap, HashMap};
use std::path::Path as FilePath;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime};

use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncSeekExt};
use tokio::sync::{watch, Semaphore};

use super::uploads::PATH as MACHINE_PATH;
use super::*;
use crate::machine_link::LinkResponse;
use crate::uploads::{MAX_BYTES, PIECE};

/// Files on their way at once; the others wait their turn.
static AT_ONCE: Semaphore = Semaphore::const_new(2);
/// How long a call for one piece may take, on a slow line.
const PIECE_DEADLINE: Duration = Duration::from_secs(60);
/// The machine sums the whole file before it answers.
const FINISH_DEADLINE: Duration = Duration::from_secs(180);
const FIRST_PIECE: usize = 1024 * 1024;
const SMALLEST_PIECE: usize = 128 * 1024;
/// The relay drops a connection that sends it over 100 frames of 64 KB a
/// second for a while (`apps/relay`), and everything else of the machine
/// with it: by it, one piece at a time for all the files, and no faster
/// than half of that.
const RELAY_PIECE: usize = 1024 * 1024;
const RELAY_PACE: Duration = Duration::from_millis(450);
static RELAY_TURN: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
const TRY_AGAIN: Duration = Duration::from_secs(2);
/// Out of reach and followed by nobody for this long: given up on.
const ALONE_FOR: Duration = Duration::from_secs(10 * 60);

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "state")]
pub(super) enum Step {
    /// Others go first.
    Queued,
    #[serde(rename_all = "camelCase")]
    Sending { seconds_left: Option<u64> },
    /// The machine does not answer: it goes on when it does.
    Away,
    /// There, and its path there.
    #[serde(rename_all = "camelCase")]
    There { path: String, upload: String },
    /// Why it cannot go: a code the app words, and what the machine said.
    Failed { code: &'static str, message: String },
}

impl Step {
    fn over(&self) -> bool {
        matches!(self, Self::There { .. } | Self::Failed { .. })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(super) struct Going {
    #[serde(flatten)]
    pub step: Step,
    pub sent: u64,
    pub total: u64,
}

struct Sending {
    going: watch::Sender<Going>,
    given_up: AtomicBool,
    /// When somebody last asked how it goes.
    asked: Mutex<Instant>,
}

impl Sending {
    fn step(&self, step: Step) {
        self.going.send_modify(|going| going.step = step);
    }

    fn fail(&self, code: &'static str, message: impl Into<String>) {
        self.step(Step::Failed {
            code,
            message: message.into(),
        });
    }

    fn asked(&self) {
        *self.asked.lock().unwrap_or_else(|e| e.into_inner()) = Instant::now();
    }

    fn alone(&self) -> bool {
        // A message waiting for it listens to `going`.
        self.going.receiver_count() == 0
            && self
                .asked
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .elapsed()
                > ALONE_FOR
    }
}

/// A file as it was when it started: another version is another file.
#[derive(Clone, PartialEq, Eq, Hash)]
struct Key {
    machine: String,
    path: String,
    size: u64,
    changed: Option<SystemTime>,
}

fn all() -> std::sync::MutexGuard<'static, HashMap<Key, Arc<Sending>>> {
    static ALL: OnceLock<Mutex<HashMap<Key, Arc<Sending>>>> = OnceLock::new();
    ALL.get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|error| error.into_inner())
}

pub(super) fn routes() -> Router<HttpState> {
    Router::new()
        .route("/api/v1/machines/:id/files", post(follow))
        .route("/api/v1/machines/:id/files/cancel", post(cancel))
}

#[derive(Deserialize)]
struct Files {
    paths: Vec<String>,
}

async fn follow(
    State(backend): State<Arc<HttpBackend>>,
    device: Option<axum::Extension<PairedDeviceIdentity>>,
    Path(id): Path<String>,
    Json(input): Json<Files>,
) -> Result<Json<Value>, HttpApiError> {
    super::machines::operator(&device)?;
    let files: Vec<Value> = input
        .paths
        .iter()
        .map(|path| {
            let sending = ensure(&backend, &id, path);
            sending.asked();
            let mut said = json!(*sending.going.borrow());
            said["file"] = json!(path);
            said
        })
        .collect();
    Ok(Json(json!({ "files": files })))
}

#[derive(Deserialize)]
struct File {
    path: String,
}

async fn cancel(
    device: Option<axum::Extension<PairedDeviceIdentity>>,
    Path(id): Path<String>,
    Json(input): Json<File>,
) -> Result<Json<Value>, HttpApiError> {
    super::machines::operator(&device)?;
    // One already there stays: a message may be naming it, and the machine
    // removes by itself what none ever names.
    all().retain(|key, sending| {
        let this = key.machine == id && key.path == input.path;
        if this && !matches!(sending.going.borrow().step, Step::There { .. }) {
            sending.given_up.store(true, Ordering::Relaxed);
            sending.fail("canceled", "");
            return false;
        }
        true
    });
    Ok(Json(json!({ "canceled": true })))
}

/// The file on its way to the machine, started when it was not. One that
/// failed starts again only as another version, or once forgotten.
fn ensure(backend: &Arc<HttpBackend>, machine: &str, path: &str) -> Arc<Sending> {
    let about = std::fs::metadata(path);
    let key = Key {
        machine: machine.to_string(),
        path: path.to_string(),
        size: about.as_ref().map_or(0, |about| about.len()),
        changed: about.as_ref().ok().and_then(|about| about.modified().ok()),
    };
    let mut all = all();
    if let Some(sending) = all.get(&key) {
        return sending.clone();
    }
    let sending = Arc::new(Sending {
        going: watch::channel(Going {
            step: Step::Queued,
            sent: 0,
            total: key.size,
        })
        .0,
        given_up: AtomicBool::new(false),
        asked: Mutex::new(Instant::now()),
    });
    match about {
        Err(error) => sending.fail("unreadable", error.to_string()),
        Ok(about) if about.is_dir() => sending.fail("folder", "é uma pasta, e só arquivos vão"),
        Ok(about) if about.len() > MAX_BYTES => sending.fail("too_large", "o limite é 2 GB"),
        Ok(_) => {
            let (backend, sending, key) = (backend.clone(), sending.clone(), key.clone());
            tokio::spawn(async move { send(&backend, &key, &sending).await });
        }
    }
    all.insert(key, sending.clone());
    sending
}

/// Forgets a file, so that it goes again from the start.
fn forget(sending: &Arc<Sending>) {
    all().retain(|_, known| !Arc::ptr_eq(known, sending));
}

/// The file's path on the machine, once it is there, kept for as long as
/// `session` is; or why it cannot go.
pub(super) async fn there(
    backend: &Arc<HttpBackend>,
    machine: &str,
    session: &str,
    path: &str,
) -> Result<String, String> {
    // Twice: the machine may have let go of one sent long ago.
    for _ in 0..2 {
        let sending = ensure(backend, machine, path);
        let mut going = sending.going.subscribe();
        let step = going
            .wait_for(|going| going.step.over())
            .await
            .map(|going| going.step.clone())
            .map_err(|_| "o envio parou".to_string())?;
        let (path, upload) = match step {
            Step::There { path, upload } => (path, upload),
            Step::Failed { message, .. } => {
                // Sending the message again tries the file again.
                forget(&sending);
                return Err(message);
            }
            _ => continue,
        };
        let kept = ask(
            backend,
            machine,
            &format!("{MACHINE_PATH}/{upload}/keep"),
            json!({ "sessionId": session }),
            PIECE_DEADLINE,
        )
        .await?;
        if kept.status == 200 {
            return Ok(path);
        }
        forget(&sending);
    }
    Err("a máquina não guardou o arquivo".to_string())
}

async fn ask(
    backend: &HttpBackend,
    machine: &str,
    path: &str,
    body: Value,
    deadline: Duration,
) -> Result<LinkResponse, String> {
    let kind = BTreeMap::from([("content-type".to_string(), "application/json".to_string())]);
    backend
        .machines()
        .request_within(
            machine,
            "POST",
            path,
            kind,
            body.to_string().into_bytes(),
            deadline,
        )
        .await
        .map_err(|error| error.to_string())
}

/// Why a try stopped.
enum Stop {
    /// The machine did not answer; what it has stays.
    Away,
    /// The machine lost what it had: from the start.
    Over,
    Failed(&'static str, String),
}

/// What the machine answered, when it took it.
fn taken(answer: LinkResponse) -> Result<Value, Stop> {
    let said: Value = serde_json::from_slice(&answer.body).unwrap_or(Value::Null);
    let code = said["error"]["code"].as_str().unwrap_or_default();
    match (answer.status, code) {
        (200, _) => Ok(said),
        (404, "not_found") => Err(Stop::Over),
        // A DCC from before these routes.
        (404 | 405, _) => Err(Stop::Failed(
            "outdated",
            "o DCC da máquina precisa ser atualizado".into(),
        )),
        (500..=599, _) => Err(Stop::Away),
        (_, code) => Err(Stop::Failed(
            match code {
                "no_space" => "no_space",
                "too_large" => "too_large",
                _ => "refused",
            },
            said["error"]["message"]
                .as_str()
                .unwrap_or("ela não aceitou o arquivo")
                .to_string(),
        )),
    }
}

async fn send(backend: &HttpBackend, key: &Key, sending: &Sending) {
    let Ok(_turn) = AT_ONCE.acquire().await else {
        return;
    };
    sending.step(Step::Sending { seconds_left: None });
    let mut upload = None;
    let mut starts = 0;
    while !sending.given_up.load(Ordering::Relaxed) {
        match go(backend, key, sending, &mut upload).await {
            Ok(path) => {
                let upload = upload.unwrap_or_default();
                return sending.step(Step::There { path, upload });
            }
            Err(Stop::Failed(code, message)) => return sending.fail(code, message),
            Err(Stop::Over) => {
                upload = None;
                starts += 1;
                if starts > 2 {
                    return sending.fail("refused", "a máquina não guardou o arquivo");
                }
            }
            Err(Stop::Away) => {
                sending.step(Step::Away);
                if sending.alone() {
                    all().remove(key);
                    return sending.fail("away", "a máquina não respondeu");
                }
                tokio::time::sleep(TRY_AGAIN).await;
            }
        }
    }
    // Given up on: what is there goes too.
    if let Some(upload) = upload {
        let path = format!("{MACHINE_PATH}/{upload}/cancel");
        let _ = ask(backend, &key.machine, &path, json!({}), PIECE_DEADLINE).await;
    }
}

/// One try, from where the machine is: the file's path there.
async fn go(
    backend: &HttpBackend,
    key: &Key,
    sending: &Sending,
    upload: &mut Option<String>,
) -> Result<String, Stop> {
    let unreadable = |error: std::io::Error| Stop::Failed("unreadable", error.to_string());
    let away = |_: String| Stop::Away;
    let id = match upload {
        Some(id) => id.clone(),
        None => {
            let name = FilePath::new(&key.path)
                .file_name()
                .map(|name| name.to_string_lossy().to_string())
                .unwrap_or_default();
            let body = json!({ "name": name, "size": key.size });
            let answer = ask(backend, &key.machine, MACHINE_PATH, body, PIECE_DEADLINE).await;
            let said = taken(answer.map_err(away)?)?;
            let id = said["id"].as_str().unwrap_or_default().to_string();
            upload.insert(id).clone()
        }
    };
    let mut file = tokio::fs::File::open(&key.path).await.map_err(unreadable)?;
    let mut sum = Sha256::new();
    // An empty piece asks how much is there.
    let mut here = put(backend, key, &id, 0, Vec::new()).await?;
    sending.going.send_modify(|going| going.sent = here);
    let mut read = 0;
    let mut pace = Pace::default();
    let mut size = FIRST_PIECE;
    let mut piece = vec![0u8; PIECE];
    while read < key.size {
        if sending.given_up.load(Ordering::Relaxed) {
            return Err(Stop::Away);
        }
        let direct = crate::machine_direct::is_open(&key.machine);
        if !direct {
            size = size.min(RELAY_PIECE);
        }
        let want = size.min((key.size - read) as usize);
        // Cut while it was going: the sum could never match.
        file.read_exact(&mut piece[..want])
            .await
            .map_err(|_| Stop::Failed("changed", "o arquivo mudou durante o envio".into()))?;
        sum.update(&piece[..want]);
        let end = read + want as u64;
        while here < end {
            if here < read {
                return Err(Stop::Over);
            }
            let from = (here - read) as usize;
            let began = Instant::now();
            let relay = match direct {
                true => None,
                false => Some(RELAY_TURN.lock().await),
            };
            let turn = Instant::now();
            let now = put(backend, key, &id, here, piece[from..want].to_vec()).await?;
            if relay.is_some() {
                tokio::time::sleep(RELAY_PACE.saturating_sub(turn.elapsed())).await;
            }
            drop(relay);
            let took = began.elapsed();
            size = next_piece(size, took);
            if now <= here {
                return Err(Stop::Over);
            }
            pace.piece(now - here, took);
            here = now;
            sending.going.send_modify(|going| {
                going.sent = here;
                going.step = Step::Sending {
                    seconds_left: pace.left(key.size - here),
                };
            });
        }
        read = end;
    }
    // One more byte: it grew, and what went is only its start.
    file.seek(std::io::SeekFrom::Start(key.size))
        .await
        .map_err(unreadable)?;
    if file.read(&mut piece[..1]).await.map_err(unreadable)? > 0 {
        return Err(Stop::Failed(
            "changed",
            "o arquivo mudou durante o envio".into(),
        ));
    }
    let body = json!({ "sha256": format!("{:x}", sum.finalize()) });
    let path = format!("{MACHINE_PATH}/{id}/finish");
    let answer = ask(backend, &key.machine, &path, body, FINISH_DEADLINE).await;
    let said = taken(answer.map_err(away)?)?;
    said["path"]
        .as_str()
        .map(str::to_string)
        .ok_or_else(|| Stop::Failed("refused", "ela não aceitou o arquivo".into()))
}

/// Puts a piece at `offset`: how much the machine has now.
async fn put(
    backend: &HttpBackend,
    key: &Key,
    id: &str,
    offset: u64,
    bytes: Vec<u8>,
) -> Result<u64, Stop> {
    let kind = BTreeMap::from([(
        "content-type".to_string(),
        "application/octet-stream".to_string(),
    )]);
    let path = format!("{MACHINE_PATH}/{id}/bytes?offset={offset}");
    let answer = backend
        .machines()
        .request_within(&key.machine, "POST", &path, kind, bytes, PIECE_DEADLINE)
        .await
        .map_err(|_| Stop::Away)?;
    taken(answer)?["received"].as_u64().ok_or(Stop::Away)
}

/// Pieces that take about a second: larger on a good line, where each
/// round trip counts, and smaller on a slow one, which others share.
fn next_piece(size: usize, took: Duration) -> usize {
    match took.as_millis() {
        0..500 => (size * 2).min(PIECE),
        500..2000 => size,
        _ => (size / 2).max(SMALLEST_PIECE),
    }
}

/// How long is left, from the speed of the last pieces: the route to a
/// machine can change on the way, and with it the speed many times over.
#[derive(Default)]
struct Pace {
    /// Bytes a second.
    speed: Option<f64>,
}

impl Pace {
    fn piece(&mut self, bytes: u64, took: Duration) {
        let now = bytes as f64 / took.as_secs_f64().max(0.001);
        self.speed = Some(self.speed.map_or(now, |before| before * 0.7 + now * 0.3));
    }

    fn left(&self, bytes: u64) -> Option<u64> {
        self.speed.map(|speed| (bytes as f64 / speed).ceil() as u64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(status: u16, body: Value) -> LinkResponse {
        LinkResponse {
            status,
            headers: Default::default(),
            body: body.to_string().into_bytes(),
        }
    }

    #[test]
    fn an_answer_says_whether_to_go_on_start_over_or_stop() {
        assert!(taken(answer(200, json!({ "received": 3 }))).is_ok());
        let code = |status, code: &str| {
            taken(answer(
                status,
                json!({ "error": { "code": code, "message": "m" } }),
            ))
        };
        assert!(matches!(code(404, "not_found"), Err(Stop::Over)));
        assert!(matches!(code(502, "bad_gateway"), Err(Stop::Away)));
        assert!(matches!(
            code(409, "no_space"),
            Err(Stop::Failed("no_space", message)) if message == "m"
        ));
        // A machine from before: the route is not there at all.
        assert!(matches!(
            taken(answer(404, Value::Null)),
            Err(Stop::Failed("outdated", _))
        ));
    }

    #[test]
    fn the_pieces_follow_the_line() {
        let mib = 1024 * 1024;
        assert_eq!(next_piece(mib, Duration::from_millis(80)), 2 * mib);
        assert_eq!(next_piece(PIECE, Duration::from_millis(80)), PIECE);
        assert_eq!(next_piece(mib, Duration::from_secs(1)), mib);
        assert_eq!(next_piece(mib, Duration::from_secs(9)), mib / 2);
        assert_eq!(
            next_piece(SMALLEST_PIECE, Duration::from_secs(9)),
            SMALLEST_PIECE
        );
    }

    #[test]
    fn the_time_left_follows_a_line_that_got_faster() {
        let mut pace = Pace::default();
        assert_eq!(pace.left(1000), None);
        pace.piece(10, Duration::from_secs(1));
        assert_eq!(pace.left(1000), Some(100));
        for _ in 0..12 {
            pace.piece(100, Duration::from_secs(1));
        }
        assert_eq!(pace.left(1000), Some(11));
    }

    #[test]
    fn a_step_reads_as_the_app_expects_it() {
        let going = Going {
            step: Step::Sending {
                seconds_left: Some(5),
            },
            sent: 42,
            total: 128,
        };
        assert_eq!(
            json!(going),
            json!({ "state": "sending", "secondsLeft": 5, "sent": 42, "total": 128 })
        );
        assert_eq!(json!(Step::Away)["state"], "away");
    }
}
