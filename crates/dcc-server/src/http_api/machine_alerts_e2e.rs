//! One notification for a moment of a machine's task, through a real relay:
//! the phone has its token on the computer and on the machine, each with a
//! fake Expo of its own. Run by `node scripts/e2e-remote.mjs`.
use std::collections::BTreeMap;
use std::sync::Mutex;

use super::machine_phones_e2e::{desk_notifying, introduced_phone, talk, until, Desk};
use super::*;
use crate::machine_link::MachineLink;
use crate::remote_push::{Attention, AttentionKind};

type Sent = Arc<Mutex<Vec<Value>>>;

/// A push service, and the switch that makes it refuse.
async fn fake_expo() -> (String, Sent, Arc<Mutex<bool>>) {
    let sent = Sent::default();
    let down = Arc::new(Mutex::new(false));
    let is_down = down.clone();
    let took = sent.clone();
    let send = move |Json(messages): Json<Vec<Value>>| async move {
        if *is_down.lock().unwrap() {
            return Err(StatusCode::BAD_REQUEST);
        }
        let tickets: Vec<Value> = messages
            .iter()
            .map(|_| json!({ "status": "ok", "id": "t" }))
            .collect();
        took.lock().unwrap().extend(messages);
        Ok(Json(json!({ "data": tickets })))
    };
    let app = Router::new().route("/send", post(send));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (base, sent, down)
}

async fn tell(link: &MachineLink, path: &str, body: Value) {
    let headers = BTreeMap::from([("content-type".to_string(), "application/json".to_string())]);
    let answer = link
        .request("PUT", path, headers, serde_json::to_vec(&body).unwrap())
        .await
        .unwrap();
    assert_eq!(answer.status, 200, "{path}");
}

/// A turn ends on the machine.
fn finishes(machine: &Desk, turn: &str) {
    let _ = machine.backend.attention.send(Attention {
        kind: AttentionKind::Completed,
        session_id: "on-machine".into(),
        key: format!("turn:on-machine:{turn}"),
        about: None,
        notified: Vec::new(),
    });
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_phone_hears_once_from_its_computer_or_the_machine() {
    let Ok(relay) = std::env::var("DCC_E2E_RELAY_URL") else {
        eprintln!("DCC_E2E_RELAY_URL not set; run `node scripts/e2e-remote.mjs`");
        return;
    };
    let root = tempfile::tempdir().unwrap();
    let home = std::fs::canonicalize(root.path()).unwrap();
    std::env::set_var("HOME", &home);
    let (machine_expo, by_machine, _) = fake_expo().await;
    let (computer_expo, by_computer, computer_down) = fake_expo().await;
    let machine = desk_notifying(&home, "machine", &relay, &machine_expo).await;
    let computer = desk_notifying(&home, "computer", &relay, &computer_expo).await;
    talk(&machine, "on-machine").await;
    computer
        .backend
        .machines()
        .pair(&machine.link().await, Some("Servidor".into()), || {})
        .await
        .unwrap();
    machine_lists::start(computer.backend.clone());
    let phone = introduced_phone(&computer).await;
    let direct = MachineLink::connect(&phone.machine, &phone.identity)
        .await
        .unwrap();
    for link in [&phone.by_computer, &direct] {
        let token = json!({ "token": "ExponentPushToken[phone]", "platform": "ios" });
        tell(link, "/api/v1/remote/push-token", token).await;
    }
    let counts = || {
        (
            by_computer.lock().unwrap().len(),
            by_machine.lock().unwrap().len(),
        )
    };
    let followed = || async { machine.hub.push_handoff().followed() };
    until("the computer follows the machine", followed).await;

    // Both could: the computer does.
    finishes(&machine, "1");
    until("the computer notified", || async { counts().0 == 1 }).await;
    // Past the machine's wait.
    tokio::time::sleep(Duration::from_secs(11)).await;
    assert_eq!(counts(), (1, 0));

    // Its push service is down: the machine, after waiting.
    *computer_down.lock().unwrap() = true;
    finishes(&machine, "2");
    until("the machine notified instead", || async { counts().1 == 1 }).await;
    assert_eq!(counts(), (1, 1));
    *computer_down.lock().unwrap() = false;

    // The app is open on the machine's side alone: still nobody.
    let presence = |state: &str| json!({ "state": state });
    tell(&direct, "/api/v1/remote/presence", presence("active")).await;
    finishes(&machine, "3");
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert_eq!(counts(), (1, 1));
    tell(&direct, "/api/v1/remote/presence", presence("background")).await;

    // The computer is not reached: the machine at once, and the computer
    // leaves it alone when it hears of it later.
    machine.hub.set_relay_url(None).await.unwrap();
    until("the computer is gone", || async {
        !machine.hub.push_handoff().followed()
    })
    .await;
    finishes(&machine, "4");
    until("the machine notified", || async { counts().1 == 2 }).await;
    machine.on().await;
    until("the computer is back", followed).await;
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert_eq!(counts(), (1, 2));
    let said = by_machine.lock().unwrap()[0].clone();
    assert_eq!(said["data"]["sessionId"], "on-machine");
}
