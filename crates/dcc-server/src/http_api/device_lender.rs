//! This Mac's simulator for the agents of the paired machines
//! (`device_lend`): it listens to each machine's calls while the machine
//! answers, asks the person the first time, runs the call here and sends
//! the result back. A machine reaches the simulator and nothing else: only
//! `dcc_device_*`, only for its own conversations, never a file of this Mac.
//!
//! `GET`/`PUT /api/v1/machines/:id/simulator` is the switch in Máquinas:
//! `{allowed, simulators}` (`simulators` false: no Xcode here).

use std::collections::HashSet;
use std::sync::Mutex;

use super::machine_lists::{lists, read_list, MachineConversation, Reach};
use super::machine_tasks::{id as plain_id, machine_json, operator};
use super::*;
use crate::device_lend::permission::{permission, Asked, Decision};
use crate::device_lend::{project, stream};
use crate::device_tools;
use crate::machine_link::StreamItem;

/// How often the machines, and the panel here, are looked at.
const EVERY: Duration = Duration::from_secs(2);
/// A machine whose stream ended (an older DCC, or it left) is tried again.
const RETRY: Duration = Duration::from_secs(10);

pub(super) fn routes() -> Router<HttpState> {
    Router::new().route("/api/v1/machines/:id/simulator", get(read).put(change))
}

/// Listens for the life of the process, once this app has a simulator.
pub(crate) fn start(backend: Arc<HttpBackend>) {
    static STARTED: OnceLock<()> = OnceLock::new();
    if !cfg!(target_os = "macos") || STARTED.set(()).is_err() {
        return;
    }
    crate::runtime::spawn(async move {
        let following: Arc<Mutex<HashSet<String>>> = Arc::default();
        loop {
            tokio::time::sleep(EVERY).await;
            if !device_tools::has_host() {
                continue;
            }
            for tasks in lists().all() {
                let new = tasks.reach == Reach::Online
                    && following
                        .lock()
                        .is_ok_and(|mut following| following.insert(tasks.machine.clone()));
                if !new {
                    continue;
                }
                let (backend, following) = (backend.clone(), following.clone());
                crate::runtime::spawn(async move {
                    listen(&backend, &tasks.machine).await;
                    tokio::time::sleep(RETRY).await;
                    if let Ok(mut following) = following.lock() {
                        following.remove(&tasks.machine);
                    }
                });
            }
        }
    });
}

/// One machine's calls, until its stream ends.
async fn listen(backend: &Arc<HttpBackend>, machine: &str) {
    let computer = tokio::task::spawn_blocking(crate::machines::this_computer_name)
        .await
        .unwrap_or_default();
    let computer: String = url::form_urlencoded::byte_serialize(computer.as_bytes()).collect();
    let path = format!("{}?computer={computer}", stream::PATH);
    let Ok(mut events) = backend.machines().subscribe(machine, &path).await else {
        return;
    };
    let mut look = tokio::time::interval(EVERY);
    let mut told = false;
    loop {
        tokio::select! {
            item = events.recv() => match item {
                Some(StreamItem::Event(event)) if event.event == stream::CALL => {
                    let (backend, machine) = (backend.clone(), machine.to_string());
                    crate::runtime::spawn(async move { take(&backend, &machine, event.data).await });
                }
                Some(StreamItem::Event(_)) => {}
                Some(StreamItem::End(_)) | None => return,
            },
            _ = look.tick() => {
                // Its agents look at their visible changes while the person
                // has the simulator on screen, as this Mac's own do.
                let open = dcc_tauri::device_routing::device_panel_open();
                if open != told {
                    let body = json!({ "open": open });
                    let said = machine_json(
                        backend, machine, "POST", "/api/v1/device-lend/panel", Some(&body),
                    );
                    if said.await.is_ok() {
                        told = open;
                    }
                }
            }
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Call {
    id: String,
    session_id: String,
    name: String,
    #[serde(default)]
    arguments: Option<Value>,
}

/// Takes a call, runs it and answers.
async fn take(backend: &Arc<HttpBackend>, machine: &str, data: Value) {
    let Ok(call) = serde_json::from_value::<Call>(data) else {
        return;
    };
    let Ok(id) = plain_id(&call.id) else {
        return;
    };
    let path = format!("/api/v1/device-lend/calls/{id}");
    let taken = json!({ "taken": true });
    if machine_json(backend, machine, "POST", &path, Some(&taken))
        .await
        .is_err()
    {
        return;
    }
    let result = run(backend, machine, &call)
        .await
        .unwrap_or_else(|why| json!({"content":[{"type":"text","text":why}],"isError":true}));
    let answer = json!({ "result": result });
    if let Err(error) = machine_json(backend, machine, "POST", &path, Some(&answer)).await {
        eprintln!("[DCC][device-lender] {error}");
    }
}

async fn run(backend: &Arc<HttpBackend>, machine: &str, call: &Call) -> Result<Value, String> {
    // What a machine sends is checked again here.
    if !device_tools::is_device_tool(&call.name)
        || !device_tools::call_is_well_formed(&call.name, &call.arguments)
    {
        return Err("invalid arguments".into());
    }
    if call.name == "dcc_device_install" {
        return Err("A build made on this machine cannot be installed on the Mac's simulator yet: only projects that open in Expo Go, or a web page.".into());
    }
    let conversation = conversation(backend, machine, &call.session_id).await?;
    let allowed = permission().allowed(machine);
    if call.name == "dcc_device_open" && !allowed {
        ask(machine, call, conversation).await?;
    } else if !allowed {
        return Err("The user has not allowed this machine to use the simulator of their Mac yet. Call dcc_device_open with a reason: it asks them.".into());
    }
    if call.name == "dcc_device_open_url" {
        let url = device_tools::url_argument(&call.arguments).ok_or("invalid arguments")?;
        if let Some(target) = project::target(&url) {
            let device = device_tools::session_device(&call.session_id)?;
            if let Ok(host) = device_tools::host() {
                host.did(
                    &device.udid,
                    device_tools::DeviceAction::OpenUrl(url.clone()),
                );
            }
            let expo = target.expo;
            project::open(&device.udid, machine, target).await?;
            let expo_go = if expo {
                " Expo Go may show its own home for a while before the app: look again instead of opening the link again."
            } else {
                ""
            };
            return Ok(json!({"content":[{"type":"text","text":format!(
                "Opened {url}. An app takes a few seconds to load the first time: look with dcc_device_screenshot.{expo_go}"
            )}]}));
        }
    }
    device_tools::dispatch_lent(&call.session_id, &call.name, call.arguments.clone()).await
}

/// The machine's own conversation the call is for: another's, or one of
/// this Mac's, is refused.
pub(super) async fn conversation(
    backend: &Arc<HttpBackend>,
    machine: &str,
    session: &str,
) -> Result<MachineConversation, String> {
    if let Some(known) = lists().conversation_on(machine, session) {
        return Ok(known);
    }
    // Newer than the last list read.
    read_list(backend, machine).await;
    lists()
        .conversation_on(machine, session)
        .ok_or_else(|| "the Mac does not know this conversation yet; try again".into())
}

async fn ask(machine: &str, call: &Call, conversation: MachineConversation) -> Result<(), String> {
    let (udid, reason) =
        device_tools::open_arguments(&call.arguments).ok_or("invalid arguments")?;
    if reason.is_empty() {
        return Err(
            "Say why in `reason`, in the user's language: they are asked to allow it.".into(),
        );
    }
    let (_, simulator) = device_tools::host()?.choose(&call.session_id, udid).await?;
    let name = lists()
        .reach_of(machine)
        .map(|(name, _)| name)
        .unwrap_or_default();
    let decision = permission()
        .ask(
            machine,
            Asked {
                workspace_id: conversation.task,
                session_id: call.session_id.clone(),
                provider_id: conversation.provider_id,
                machine: name,
                simulator,
                reason,
            },
        )
        .await;
    match decision {
        Decision::Allowed => Ok(()),
        Decision::Denied => Err(
            "The user did not allow using the simulator of their Mac. Go on without it and do not ask again in this turn.".into(),
        ),
        Decision::TimedOut => Err(
            "The user did not answer the request to use the simulator of their Mac in time, and it closed. Do not ask again in this turn. Say that they can ask you again when they are at the Mac or the phone, or turn on \"Simulador deste Mac\" in Máquinas, on this machine's page.".into(),
        ),
    }
}

async fn state(id: &str) -> Value {
    let simulators =
        tokio::task::spawn_blocking(|| device_tools::simctl(&["list", "runtimes", "-j"]).is_ok())
            .await
            .unwrap_or(false);
    json!({ "allowed": permission().allowed(id), "simulators": simulators })
}

async fn read(
    device: Option<axum::Extension<PairedDeviceIdentity>>,
    Path(id): Path<String>,
) -> Result<Json<Value>, HttpApiError> {
    operator(&device)?;
    Ok(Json(state(&id).await))
}

#[derive(Deserialize)]
struct Change {
    allowed: bool,
}

async fn change(
    device: Option<axum::Extension<PairedDeviceIdentity>>,
    Path(id): Path<String>,
    Json(input): Json<Change>,
) -> Result<Json<Value>, HttpApiError> {
    operator(&device)?;
    if input.allowed && !lists().is_paired(&id) {
        return Err(HttpApiError::NotFound("máquina não pareada".into()));
    }
    permission()
        .set(&id, input.allowed)
        .map_err(HttpApiError::internal)?;
    Ok(Json(state(&id).await))
}
