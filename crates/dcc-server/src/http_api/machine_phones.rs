//! The person's phones reach their machines with this computer off
//! (`crate::phone_introductions`).
//!
//! On the machine, `PUT /api/v1/machine/phones` takes the list of a paired
//! computer: only on its paired channel, which says which computer asks.
//!
//! On the computer, each machine gets the whole list on every contact and
//! whenever a phone pairs or is revoked. A phone asks where its machines are
//! (`GET /api/v1/phone/machines`) and leaves (`POST /api/v1/phone/leave`)
//! for itself only.
use std::collections::{BTreeMap, HashMap};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use super::machine_lists::{announce, lists, Reach};
use super::remote_devices::with_pairing_db;
use super::*;
use crate::machines::MachineAddress;
use crate::pairing::{ClientKind, PairedDeviceSummary};
use crate::phone_introductions::{self as introductions, Leaving, Phone, Received};

const PHONES: &str = "/api/v1/machine/phones";
const DEADLINE: Duration = Duration::from_secs(15);
/// A phone waits this long for a machine to take it before being answered
/// with the ones that already did.
const PHONE_WAITS: Duration = Duration::from_secs(5);
/// Lets the answer to a phone that leaves go out before its channel closes.
const GOODBYE: Duration = Duration::from_millis(500);

pub(super) fn routes() -> Router<HttpState> {
    Router::new()
        .route(PHONES, axum::routing::put(receive))
        .route("/api/v1/phone/machines", get(own_machines))
        .route("/api/v1/phone/leave", post(leave))
}

// ---------- on the machine ----------

#[derive(Debug, Serialize, Deserialize)]
struct PhoneList {
    phones: Vec<Phone>,
}

/// The device behind a call, when it is a paired one of this kind.
pub(super) async fn caller(
    backend: &HttpBackend,
    device: Option<axum::Extension<PairedDeviceIdentity>>,
    kind: ClientKind,
) -> Result<String, HttpApiError> {
    let refused = || HttpApiError::Forbidden("not for this device".into());
    let id = device.ok_or_else(refused)?.0 .0;
    let wanted = id.clone();
    let found = with_pairing_db(backend, move |conn| {
        crate::pairing::list_paired_devices(conn, false)
    })
    .await?
    .into_iter()
    .any(|device| device.device_id == wanted && device.client == kind);
    found.then_some(id).ok_or_else(refused)
}

async fn receive(
    State(backend): State<Arc<HttpBackend>>,
    device: Option<axum::Extension<PairedDeviceIdentity>>,
    Json(list): Json<PhoneList>,
) -> Result<Json<Received>, HttpApiError> {
    let computer = caller(&backend, device, ClientKind::Desktop).await?;
    let received = with_pairing_db(&backend, move |conn| {
        introductions::receive(conn, &computer, &list.phones)
    })
    .await?;
    if let Some(hub) = backend.remote() {
        for phone in &received.ended {
            hub.device_revoked(phone);
        }
    }
    Ok(Json(received))
}

// ---------- on the computer ----------

/// The list each machine last took, while it is in contact.
fn settled() -> &'static Mutex<HashMap<String, Vec<Phone>>> {
    static SETTLED: OnceLock<Mutex<HashMap<String, Vec<Phone>>>> = OnceLock::new();
    SETTLED.get_or_init(Default::default)
}

fn settled_with(machine: &str) -> Option<Vec<Phone>> {
    settled().lock().ok()?.get(machine).cloned()
}

/// The machine is no longer paired.
pub(super) fn gone(machine: &str) {
    if let Ok(mut settled) = settled().lock() {
        settled.remove(machine);
    }
}

/// A machine answers again: it may have missed anything, so it gets the
/// list whatever it took before.
pub(super) fn contact(backend: &Arc<HttpBackend>, machine: &str) {
    gone(machine);
    let (backend, machine) = (backend.clone(), machine.to_string());
    crate::runtime::spawn(async move { send(&backend, &machine).await });
}

/// Every machine in contact has this computer's phones as they are now.
pub(super) async fn settle(backend: &Arc<HttpBackend>) {
    let online = lists()
        .all()
        .into_iter()
        .filter(|machine| machine.reach == Reach::Online)
        .map(|machine| async move { send(backend, &machine.machine).await });
    futures_util::future::join_all(online).await;
}

pub(super) fn settle_soon(backend: &Arc<HttpBackend>) {
    let backend = backend.clone();
    crate::runtime::spawn(async move { settle(&backend).await });
}

fn turn_of(machine: &str) -> Arc<tokio::sync::Mutex<()>> {
    type Turns = HashMap<String, Arc<tokio::sync::Mutex<()>>>;
    static TURNS: OnceLock<Mutex<Turns>> = OnceLock::new();
    TURNS
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .entry(machine.to_string())
        .or_default()
        .clone()
}

/// Sends the list until what the machine took is what it is now: a phone
/// revoked while the list was on its way does not stay there.
async fn send(backend: &HttpBackend, machine: &str) {
    // One at a time to each: an older list never lands after a newer one.
    let turn = turn_of(machine);
    let _one = turn.lock().await;
    loop {
        // A database that does not read says nothing: never an empty list.
        let Ok(phones) = with_pairing_db(backend, introductions::own_phones).await else {
            return;
        };
        if settled_with(machine).as_ref() == Some(&phones) {
            return;
        }
        if !put(backend, machine, &phones).await {
            return;
        }
        if let Ok(mut settled) = settled().lock() {
            settled.insert(machine.to_string(), phones);
        }
    }
}

/// False when the machine did not answer: the next contact sends again.
async fn put(backend: &HttpBackend, machine: &str, phones: &[Phone]) -> bool {
    let Ok(body) = serde_json::to_vec(&json!({ "phones": phones })) else {
        return false;
    };
    let Ok(answer) = backend
        .machines()
        .request_as_paired(machine, "PUT", PHONES, body, DEADLINE)
        .await
    else {
        return false;
    };
    let received = match answer.status {
        200..=299 => match serde_json::from_slice::<Received>(&answer.body) {
            Ok(received) => received,
            Err(_) => return false,
        },
        // A machine from before this: its phones keep going through here.
        404 | 405 => Received::default(),
        _ => return false,
    };
    let id = machine.to_string();
    let changed = with_pairing_db(backend, move |conn| {
        introductions::confirmed(conn, &id, &received.active)
    })
    .await;
    if changed.as_ref().is_ok_and(|changed| *changed) {
        announce(backend);
    }
    changed.is_ok()
}

/// The machine leaves this computer: its phones go first, if it answers.
pub(super) async fn withdraw(backend: &HttpBackend, machine: &str) {
    if lists()
        .all()
        .iter()
        .any(|known| known.machine == machine && known.reach == Reach::Online)
    {
        put(backend, machine, &[]).await;
    }
    let id = machine.to_string();
    let _ = with_pairing_db(backend, move |conn| {
        introductions::forget_machine(conn, &id)
    })
    .await;
}

/// The machines the phone that asks reaches by itself.
async fn own_machines(
    State(backend): State<Arc<HttpBackend>>,
    device: Option<axum::Extension<PairedDeviceIdentity>>,
) -> Result<Json<Value>, HttpApiError> {
    let phone = caller(&backend, device, ClientKind::Phone).await?;
    // A phone that just paired asks before anything else told the machines.
    let _ = tokio::time::timeout(PHONE_WAITS, settle(&backend)).await;
    let reached = with_pairing_db(&backend, move |conn| {
        introductions::machines_of(conn, &phone)
    })
    .await?;
    let machines: Vec<MachineAddress> = addresses(&backend)
        .await?
        .into_iter()
        .filter(|machine| reached.contains(&machine.id))
        .collect();
    let name = tokio::task::spawn_blocking(crate::machines::this_computer_label)
        .await
        .map_err(|error| HttpApiError::internal(error.to_string()))?;
    Ok(Json(json!({ "name": name, "machines": machines })))
}

async fn addresses(backend: &HttpBackend) -> Result<Vec<MachineAddress>, HttpApiError> {
    backend
        .machines()
        .addresses()
        .await
        .map_err(|error| HttpApiError::internal(error.to_string()))
}

/// The person forgot this computer on the phone: it is revoked here and on
/// the machines it was introduced to.
async fn leave(
    State(backend): State<Arc<HttpBackend>>,
    device: Option<axum::Extension<PairedDeviceIdentity>>,
) -> Result<Json<Value>, HttpApiError> {
    let phone = caller(&backend, device, ClientKind::Phone).await?;
    let ended = with_pairing_db(&backend, move |conn| {
        introductions::revoke_with_introduced(conn, &phone)
    })
    .await?;
    settle_soon(&backend);
    if let Some(hub) = backend.remote() {
        crate::runtime::spawn(async move {
            tokio::time::sleep(GOODBYE).await;
            for device in ended {
                hub.device_revoked(&device);
            }
        });
    }
    Ok(Json(json!({ "ok": true })))
}

/// What "Dispositivos pareados" says of the machines, by their names.
pub(super) struct DeviceMachines {
    /// The machines each device reaches by itself, by device id.
    pub direct: BTreeMap<String, Vec<String>>,
    pub leaving: Vec<Leaving>,
}

pub(super) async fn for_devices(
    backend: &HttpBackend,
    devices: &[PairedDeviceSummary],
) -> Result<DeviceMachines, HttpApiError> {
    let names: HashMap<String, String> = addresses(backend)
        .await?
        .into_iter()
        .map(|machine| (machine.id, machine.name))
        .collect();
    let ids: Vec<String> = devices.iter().map(|d| d.device_id.clone()).collect();
    let named = move |machines: Vec<String>| -> Vec<String> {
        machines
            .iter()
            .filter_map(|id| names.get(id).cloned())
            .collect()
    };
    with_pairing_db(backend, move |conn| {
        let mut direct = BTreeMap::new();
        for id in ids {
            let machines = named(introductions::machines_of(conn, &id)?);
            if !machines.is_empty() {
                direct.insert(id, machines);
            }
        }
        let leaving = introductions::leaving(conn)?
            .into_iter()
            .map(|leaving| Leaving {
                machines: named(leaving.machines),
                ..leaving
            })
            .filter(|leaving| !leaving.machines.is_empty())
            .collect();
        Ok(DeviceMachines { direct, leaving })
    })
    .await
}
