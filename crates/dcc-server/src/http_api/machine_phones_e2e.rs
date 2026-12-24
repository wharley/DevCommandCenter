//! A phone reaching a machine by itself, through a real relay: two DCCs
//! (a computer and a machine) and a phone, each with its own key. Run by
//! `node scripts/e2e-remote.mjs`, which starts the relay and sets
//! `DCC_E2E_RELAY_URL`; without it the test does nothing.
use std::collections::BTreeMap;
use std::path::Path;

use base64::Engine as _;
use dcc_core::domain::{
    ProjectId, Session, SessionEventKind, SessionEventRecord, SessionId, SessionState, Thread,
    ThreadId, TurnId, Workspace, WorkspaceId, WorkspaceState,
};
use dcc_core::ports::{SessionEventRepo, SessionRepo, ThreadRepo, WorkspaceRepo};
use dcc_remote::noise::StaticKeypair;
use dcc_remote::offer::PairingOffer;

use super::*;
use crate::machine_link::{LinkError, LinkIdentity, MachineLink, MachineTarget};
use crate::remote_connector::RemoteEvent;

pub(super) struct Desk {
    pub(super) backend: Arc<HttpBackend>,
    pub(super) hub: Arc<RemoteHub>,
    relay: String,
    db_path: std::path::PathBuf,
}

/// One DCC on its own database, reached by the relay; its person says yes
/// to everyone. Its notifications go nowhere.
async fn desk(home: &Path, name: &str, relay: &str) -> Desk {
    desk_notifying(home, name, relay, "http://127.0.0.1:9").await
}

/// The same with its own push service.
pub(super) async fn desk_notifying(home: &Path, name: &str, relay: &str, push: &str) -> Desk {
    let dir = home.join(name);
    std::fs::create_dir_all(&dir).unwrap();
    let db_path = dir.join("state.sqlite");
    let state = SessionCommandState::new_headless(db_path.clone(), dir.join("app-data"));
    drop(dcc_infra::db::SqliteWorkspaceRepo::open(&db_path).unwrap());
    let backend = Arc::new(HttpBackend::embedded(state).unwrap());
    let config = Arc::new(RwLock::new(HttpConfig {
        db_path: db_path.clone(),
        api_key: "k".into(),
        ..HttpConfig::default()
    }));
    let hub = RemoteHub::new(build_router(config, backend.clone()), db_path.clone()).unwrap();
    backend.attach_remote(&hub);
    hub.configure_push(crate::remote_push::PushConfig {
        api_base: push.into(),
        ..Default::default()
    });
    let mut events = hub.subscribe();
    let person = hub.clone();
    crate::runtime::spawn(async move {
        while let Ok(event) = events.recv().await {
            if let RemoteEvent::ApprovalRequested { approval } = event {
                person.respond_approval(&approval.id, true);
            }
        }
    });
    hub.start();
    let desk = Desk {
        backend,
        hub,
        relay: relay.to_string(),
        db_path,
    };
    desk.on().await;
    desk
}

impl Desk {
    pub(super) async fn on(&self) {
        self.hub
            .set_relay_url(Some(self.relay.clone()))
            .await
            .unwrap();
    }

    /// Its link, once the relay has its room.
    pub(super) async fn link(&self) -> String {
        let offer = self.hub.create_offer().await.unwrap();
        until("the relay has the room", || async {
            self.hub.status().connected
        })
        .await;
        offer.url
    }
}

pub(super) async fn until<F: std::future::Future<Output = bool>>(
    what: &str,
    check: impl Fn() -> F,
) {
    for _ in 0..200 {
        if check().await {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("never: {what}");
}

pub(super) async fn ask(link: &MachineLink, method: &str, path: &str) -> (u16, Value) {
    let answer = link
        .request(method, path, BTreeMap::new(), Vec::new())
        .await
        .unwrap();
    (
        answer.status,
        serde_json::from_slice(&answer.body).unwrap_or(Value::Null),
    )
}

/// A phone paired with the computer, and introduced to its machine.
pub(super) struct IntroducedPhone {
    pub(super) identity: LinkIdentity,
    pub(super) by_computer: MachineLink,
    pub(super) computer: MachineTarget,
    pub(super) machine: MachineTarget,
}

pub(super) async fn introduced_phone(computer: &Desk) -> IntroducedPhone {
    let identity = LinkIdentity {
        keys: StaticKeypair::generate().unwrap(),
        name: "iPhone".into(),
        platform: "ios".into(),
    };
    let offer = PairingOffer::parse(&computer.link().await).unwrap();
    let by_computer = MachineLink::pair(&offer, &identity, || {}).await.unwrap();

    // Nobody shows a second QR: the computer says where the machine is.
    until("the machine took the phone", || async {
        let (status, said) = ask(&by_computer, "GET", "/api/v1/phone/machines").await;
        assert_eq!(status, 200, "{said}");
        said["machines"].as_array().unwrap().len() == 1
    })
    .await;
    let (_, said) = ask(&by_computer, "GET", "/api/v1/phone/machines").await;
    let address = &said["machines"][0];
    assert_eq!(address["name"], "Servidor");
    assert_eq!(said["name"], crate::machines::this_computer_label());
    let key = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(address["publicKey"].as_str().unwrap())
        .unwrap();
    let target = MachineTarget {
        relay: address["relay"].as_str().unwrap().into(),
        room: address["room"].as_str().unwrap().into(),
        public_key: key.try_into().unwrap(),
    };
    IntroducedPhone {
        computer: MachineTarget::of(&offer),
        machine: target,
        identity,
        by_computer,
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_phone_reaches_a_machine_with_the_computer_off() {
    let Ok(relay) = std::env::var("DCC_E2E_RELAY_URL") else {
        eprintln!("DCC_E2E_RELAY_URL not set; run `node scripts/e2e-remote.mjs`");
        return;
    };
    let root = tempfile::tempdir().unwrap();
    let home = std::fs::canonicalize(root.path()).unwrap();
    // The machines' lists are kept under it: never the person's own.
    std::env::set_var("HOME", &home);

    let machine = desk(&home, "machine", &relay).await;
    let computer = desk(&home, "computer", &relay).await;
    computer
        .backend
        .machines()
        .pair(&machine.link().await, Some("Servidor".into()), || {})
        .await
        .unwrap();
    machine_lists::start(computer.backend.clone());

    let phone = introduced_phone(&computer).await;
    let (identity, target, by_computer) = (phone.identity, phone.machine, phone.by_computer);

    // The computer goes away; the machine answers all the same.
    drop(by_computer);
    computer.hub.set_relay_url(None).await.unwrap();
    let computer_target = phone.computer;
    until("the computer is off", || async {
        MachineLink::connect(&computer_target, &identity)
            .await
            .is_err()
    })
    .await;
    let direct = MachineLink::connect(&target, &identity).await.unwrap();
    let (status, home_list) = ask(&direct, "GET", "/api/v1/mobile/attention?own=1").await;
    assert_eq!(status, 200, "{home_list}");
    // A phone there is a phone: no terminals, no list of phones.
    for (method, path) in [
        ("GET", "/api/v1/terminals/events/stream"),
        ("PUT", "/api/v1/machine/phones"),
    ] {
        assert_eq!(ask(&direct, method, path).await.0, 403, "{path}");
    }

    // Back on, and the phone is revoked on the computer: the machine closes
    // its channel and refuses its key.
    computer.on().await;
    let phone = with_phone(&computer.backend).await;
    let revoked = crate::phone_introductions::revoke_with_introduced;
    remote_devices::with_pairing_db(&computer.backend, move |conn| revoked(conn, &phone))
        .await
        .unwrap();
    machine_phones::settle_soon(&computer.backend);
    until("the machine dropped the phone", || async {
        !direct.is_open()
    })
    .await;
    assert!(matches!(
        MachineLink::connect(&target, &identity).await,
        Err(LinkError::Refused(_) | LinkError::Denied)
    ));
}

async fn with_phone(backend: &HttpBackend) -> String {
    remote_devices::with_pairing_db(backend, |conn| {
        crate::pairing::list_paired_devices(conn, false)
    })
    .await
    .unwrap()
    .into_iter()
    .find(|device| device.device_name == "iPhone")
    .unwrap()
    .device_id
}

/// A task on a desk: its conversation has one event to replay.
pub(super) async fn talk(desk: &Desk, id: &str) {
    let state = &desk.backend.sessions;
    let (project_id, session_id) = (ProjectId("e2e-project".into()), SessionId(id.into()));
    let now = "2026-10-09T00:00:00Z".to_string();
    let workspace = Workspace {
        id: WorkspaceId(format!("{id}-workspace")),
        project_id: project_id.clone(),
        name: Some(id.into()),
        root_path: format!("/tmp/{id}"),
        base_branch: "main".into(),
        worktree_path: None,
        source: None,
        state: WorkspaceState::Ready,
        setup_report: None,
        pinned_at: None,
        snoozed_until: None,
        reopened_at: None,
        created_at: now.clone(),
        updated_at: now.clone(),
    };
    let tasks = dcc_infra::db::SqliteWorkspaceRepo::open(&desk.db_path).unwrap();
    WorkspaceRepo::save_workspace(&tasks, &workspace)
        .await
        .unwrap();
    let session = Session {
        id: session_id.clone(),
        project_id: project_id.clone(),
        workspace_id: workspace.id.clone(),
        additional_workspace_ids: Vec::new(),
        provider_id: "codex".into(),
        model: None,
        provider_runtime: None,
        working_directory_override: None,
        state: SessionState::Active,
        created_at: now.clone(),
        updated_at: now,
    };
    SessionRepo::save_session(state, &session).await.unwrap();
    let thread = Thread {
        id: ThreadId(format!("{id}-thread")),
        project_id,
        session_id: Some(session_id.clone()),
        title: id.into(),
        archived_at: None,
    };
    ThreadRepo::save_thread(state, &thread).await.unwrap();
    let said = SessionEventRecord {
        event_id: uuid::Uuid::new_v4().to_string(),
        session_id,
        sequence: 0,
        occurred_at: chrono::Utc::now().to_rfc3339(),
        kind: SessionEventKind::TurnAssistantMessageDelta {
            turn_id: TurnId("t1".into()),
            message_id: "m0".into(),
            content: "pronto".into(),
        },
    };
    SessionEventRepo::append_event(state, &said).await.unwrap();
}

/// The machine of the test below, in a process of its own: what a computer
/// knows of its machines is the process's (`machine_lists::lists`).
async fn serve_as_machine(dir: &Path, relay: &str) {
    std::env::set_var("HOME", dir);
    let machine = desk(dir, "machine", relay).await;
    talk(&machine, "on-machine").await;
    std::fs::write(dir.join("link.partial"), machine.link().await).unwrap();
    std::fs::rename(dir.join("link.partial"), dir.join("link")).unwrap();
    // Until the test ends it.
    std::future::pending::<()>().await;
}

/// The same with the app's own connections (`apps/mobile/src/backend`): they
/// follow the machine's task while the computer goes off and comes back.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_app_keeps_a_machines_tasks_with_the_computer_off() {
    let (Ok(relay), Ok(node)) = (
        std::env::var("DCC_E2E_RELAY_URL"),
        std::env::var("DCC_E2E_NODE"),
    ) else {
        eprintln!("DCC_E2E_RELAY_URL not set; run `node scripts/e2e-remote.mjs`");
        return;
    };
    if let Ok(dir) = std::env::var("DCC_E2E_MACHINE_DIR") {
        return serve_as_machine(Path::new(&dir), &relay).await;
    }
    let root = tempfile::tempdir().unwrap();
    let home = std::fs::canonicalize(root.path()).unwrap();
    std::env::set_var("HOME", &home);
    let signals = home.join("signals");
    std::fs::create_dir_all(&signals).unwrap();

    let own_dir = home.join("machine-process");
    std::fs::create_dir_all(&own_dir).unwrap();
    let _machine = tokio::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "the_app_keeps_a_machines_tasks_with_the_computer_off",
            "--nocapture",
        ])
        .env("DCC_E2E_MACHINE_DIR", &own_dir)
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let link = own_dir.join("link");
    until("the machine is up", || async { link.exists() }).await;
    let computer = desk(&home, "computer", &relay).await;
    talk(&computer, "on-computer").await;
    computer
        .backend
        .machines()
        .pair(
            &std::fs::read_to_string(&link).unwrap(),
            Some("Servidor".into()),
            || {},
        )
        .await
        .unwrap();
    machine_lists::start(computer.backend.clone());

    let repo = std::fs::canonicalize(Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")).unwrap();
    let mut app = tokio::process::Command::new(node)
        .arg(repo.join("node_modules/vitest/vitest.mjs"))
        .args(["run", "test/liveComputers.test.ts"])
        .current_dir(repo.join("apps/mobile"))
        .env(
            "DCC_E2E_PHONE",
            json!({
                "link": computer.link().await,
                "signals": signals,
                "onComputer": "on-computer",
                "onMachine": "on-machine",
            })
            .to_string(),
        )
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let status = loop {
        for what in ["computer-off", "computer-on"] {
            let done = signals.join(format!("{what}.done"));
            if signals.join(what).exists() && !done.exists() {
                match what {
                    "computer-off" => computer.hub.set_relay_url(None).await.unwrap(),
                    _ => computer.on().await,
                }
                std::fs::write(done, "").unwrap();
            }
        }
        if let Some(status) = app.try_wait().unwrap() {
            break status;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    };
    assert!(status.success(), "the phone failed: {status}");
}
