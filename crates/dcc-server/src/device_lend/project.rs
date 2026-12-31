//! A machine task's app on a simulator of this Mac: its own server there
//! (Expo's Metro, or any page), brought to the same port here, opened, and
//! watched while the simulator shows it. The panel says whether the port
//! answers and asks for Expo Go when the simulator lacks the project's; the
//! app comes back by itself when the server does.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use tokio::sync::oneshot;
use url::{Host, Url};

use super::expo_go;
use crate::machine_ports::{forward_same, keep_same, SameError};
use crate::machine_ssh;
use crate::server_install::ssh;

/// How often a project on a simulator is looked at.
const LOOK_EVERY: Duration = Duration::from_secs(3);
const PROBE_WITHIN: Duration = Duration::from_secs(3);
/// Silent this many looks, its app is opened again when it answers: a
/// shorter gap Metro's own client survives.
const SILENT_LOOKS: u32 = 2;
/// How long a simulator that is still starting is asked to open the app.
const STARTS_WITHIN: Duration = Duration::from_secs(120);
/// How long the agent's call waits for the person to install Expo Go.
const INSTALL_WITHIN: Duration = Duration::from_secs(4 * 60);

/// A link of the machine's own server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pub port: u16,
    /// The same link through this Mac's `127.0.0.1`.
    pub url: String,
    pub expo: bool,
}

/// `url` when it points at the machine itself: `localhost`, or for `exp://`
/// any address by number too (the one Expo prints is the machine's). None
/// for a site or an app's own link, opened as it is.
pub fn target(url: &str) -> Option<Target> {
    let mut parsed = Url::parse(url).ok()?;
    let expo = parsed.scheme() == "exp";
    if !expo && !matches!(parsed.scheme(), "http" | "https") {
        return None;
    }
    let host = parsed.host()?;
    let address = match &host {
        Host::Ipv4(address) => Some(std::net::IpAddr::V4(*address)),
        Host::Ipv6(address) => Some(std::net::IpAddr::V6(*address)),
        // `exp://`'s host is not read as an address by `url`.
        Host::Domain(name) => name.parse().ok(),
    };
    let own = match address {
        Some(address) => expo || address.is_loopback() || address.is_unspecified(),
        None => matches!(&host, Host::Domain(name) if name.eq_ignore_ascii_case("localhost")),
    };
    if !own {
        return None;
    }
    let port = parsed.port_or_known_default()?;
    parsed.set_host(Some("127.0.0.1")).ok()?;
    Some(Target {
        port,
        url: parsed.to_string(),
        expo,
    })
}

/// What the panel says of Expo Go.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ExpoGo {
    /// The simulator has no Expo Go for the project: "Instalar" asks.
    Missing,
    Installing,
    Failed(String),
}

/// A machine's project on a simulator, for the panel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shown {
    pub port: u16,
    /// An Expo project; a web page otherwise.
    pub expo: bool,
    pub answering: bool,
    pub expo_go: Option<ExpoGo>,
}

struct Open {
    machine: String,
    target: Target,
    answering: bool,
    /// The Expo Go it waits for: its SDK and where that stands.
    expo_go: Option<(u32, ExpoGo)>,
    /// The agent's call waiting for the install, answered with how it went.
    waiting: Option<oneshot::Sender<Result<(), String>>>,
    /// Which opening this is: an older one's watch ends.
    generation: u64,
}

#[derive(Default)]
struct Projects {
    by_udid: HashMap<String, Open>,
    generation: u64,
}

fn projects() -> &'static Mutex<Projects> {
    static PROJECTS: OnceLock<Mutex<Projects>> = OnceLock::new();
    PROJECTS.get_or_init(Mutex::default)
}

fn with<T>(udid: &str, act: impl FnOnce(&mut Open) -> T) -> Option<T> {
    projects()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .by_udid
        .get_mut(udid)
        .map(act)
}

/// The machine's project on `udid`, if there is one.
pub fn shown(udid: &str) -> Option<Shown> {
    with(udid, |open| Shown {
        port: open.target.port,
        expo: open.target.expo,
        answering: open.answering,
        expo_go: open.expo_go.as_ref().map(|(_, state)| state.clone()),
    })
}

/// Only the simulators still held by a task keep their project, and only
/// the projects left keep their port here.
pub fn keep(held: impl Fn(&str) -> bool) {
    let mut projects = projects().lock().unwrap_or_else(|e| e.into_inner());
    projects.by_udid.retain(|udid, _| held(udid));
    keep_same(|machine, port| {
        projects
            .by_udid
            .values()
            .any(|open| open.machine == machine && open.target.port == port)
            || crate::browser_lend::ports::uses(machine, port)
    });
}

/// "Instalar" or "Agora não" on the panel's Expo Go note.
pub fn answer_expo_go(udid: &str, install: bool) {
    let asked = with(udid, |open| {
        if !install {
            open.expo_go = None;
            if let Some(waiting) = open.waiting.take() {
                let _ = waiting.send(Err(
                    "The user chose not to install Expo Go now; do not ask again in this turn."
                        .into(),
                ));
            }
            return None;
        }
        let (sdk, state) = open.expo_go.as_mut()?;
        if *state == ExpoGo::Installing {
            return None;
        }
        *state = ExpoGo::Installing;
        Some((*sdk, open.generation))
    })
    .flatten();
    let Some((sdk, generation)) = asked else {
        return;
    };
    let udid = udid.to_string();
    crate::runtime::spawn(async move {
        let installed = expo_go::install(&udid, sdk).await;
        let next = with(&udid, |open| {
            if open.generation != generation {
                return None;
            }
            match &installed {
                Ok(()) => open.expo_go = None,
                Err(error) => open.expo_go = Some((sdk, ExpoGo::Failed(error.clone()))),
            }
            // A failure can be tried again: the agent goes on waiting.
            if installed.is_err() {
                return None;
            }
            // The agent's call opens it; when it gave up waiting, the app
            // opens all the same.
            let agent_opens = open
                .waiting
                .take()
                .is_some_and(|waiting| waiting.send(Ok(())).is_ok());
            (!agent_opens).then(|| open.target.clone())
        })
        .flatten();
        if let Some(target) = next {
            let _ = show(&udid, &target, true).await;
        }
    });
}

/// Opens the project; `fresh`, with the code its server has now. A
/// simulator that is still starting refuses links for a while.
async fn show(udid: &str, target: &Target, fresh: bool) -> Result<(), String> {
    let (udid, target) = (udid.to_string(), target.clone());
    tokio::task::spawn_blocking(move || {
        if target.expo {
            expo_go::before_open(&udid, fresh);
        }
        insist(STARTS_WITHIN, || {
            crate::device_tools::simctl(&["openurl", &udid, &target.url]).map(|_| ())
        })
    })
    .await
    .map_err(|error| error.to_string())?
}

/// Tries again while the simulator answers that it timed out. Blocking.
fn insist(within: Duration, mut open: impl FnMut() -> Result<(), String>) -> Result<(), String> {
    let until = std::time::Instant::now() + within;
    loop {
        match open() {
            Err(why) if why.contains("timed out") && std::time::Instant::now() < until => {
                std::thread::sleep(Duration::from_millis(500));
            }
            done => return done,
        }
    }
}

/// Whether the machine's server answers here, whatever it says.
async fn answers(port: u16) -> bool {
    reqwest::Client::new()
        .get(format!("http://127.0.0.1:{port}/status"))
        .timeout(PROBE_WITHIN)
        .send()
        .await
        .is_ok()
}

async fn bring(machine: &str, port: u16) -> Result<(), String> {
    let dir = ssh::ssh_dir();
    let route = machine_ssh::route(&dir, machine).ok_or(
        "The user's Mac has no SSH address for this machine, so its ports cannot be opened there. Ask the user to set it in Máquinas › Portas das tarefas.",
    )?;
    forward_same(&dir, machine, &route, port)
        .await
        .map_err(|error| match error {
            SameError::Taken => format!(
                "Port {port} is in use on the user's Mac by another program, and the app needs the same number on both sides. Start the server on another port here and open that one."
            ),
            SameError::Failed(why) => {
                format!("The user's Mac could not reach port {port} here: {why}")
            }
        })
}

/// Opens the machine's own link on `udid` for its agent.
pub async fn open(udid: &str, machine: &str, target: Target) -> Result<(), String> {
    // Known before its port is: `keep` closes the ports of no project.
    let generation = {
        let mut projects = projects().lock().unwrap_or_else(|e| e.into_inner());
        projects.generation += 1;
        let generation = projects.generation;
        projects.by_udid.insert(
            udid.to_string(),
            Open {
                machine: machine.to_string(),
                target: target.clone(),
                answering: true,
                expo_go: None,
                waiting: None,
                generation,
            },
        );
        generation
    };
    if let Err(why) = bring(machine, target.port).await {
        projects()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .by_udid
            .retain(|_, open| open.generation != generation);
        return Err(why);
    }
    let answering = answers(target.port).await;
    with(udid, |open| open.answering = answering);
    crate::runtime::spawn(watch(udid.to_string(), generation));
    if !answering {
        return Err(format!(
            "Nothing answers on port {} here. Start the project's server on it in the background, wait until it is up, and open the link again.",
            target.port
        ));
    }
    if target.expo {
        with_expo_go(udid, target.port).await?;
    }
    // A link to a screen inside the app goes to the one running.
    show(udid, &target, !target.url.contains("/--/")).await
}

/// Waits until the simulator has the project's Expo Go, asking the person
/// for it when it is missing.
async fn with_expo_go(udid: &str, port: u16) -> Result<(), String> {
    let Some(sdk) = missing_sdk(udid, port).await? else {
        return Ok(());
    };
    let (sender, answer) = oneshot::channel();
    with(udid, |open| {
        open.expo_go = Some((sdk, ExpoGo::Missing));
        open.waiting = Some(sender);
    })
    .ok_or("the simulator was closed")?;
    match tokio::time::timeout(INSTALL_WITHIN, answer).await {
        Ok(Ok(answer)) => answer,
        Ok(Err(_)) => Err("the simulator was closed".into()),
        Err(_) => Err(format!(
            "The simulator has no Expo Go for SDK {sdk}. DCC is asking the user, in the simulator panel on the Mac, to install it; the app opens by itself after that. Tell them so."
        )),
    }
}

/// The project's SDK when the simulator has no Expo Go for it.
async fn missing_sdk(udid: &str, port: u16) -> Result<Option<u32>, String> {
    let sdk = expo_go::project_sdk(port).await.ok_or_else(|| {
        format!("The server on port {port} did not say which Expo SDK the project uses. Is it `npx expo start`?")
    })?;
    let installed = {
        let udid = udid.to_string();
        tokio::task::spawn_blocking(move || expo_go::installed(&udid, sdk))
            .await
            .map_err(|error| error.to_string())?
    };
    Ok((!installed).then_some(sdk))
}

/// The server is back: its app opens, or the panel asks for the Expo Go
/// it needs (installing it opens the app).
async fn open_again(udid: &str, target: &Target) {
    if target.expo {
        match missing_sdk(udid, target.port).await {
            Ok(None) => {}
            Ok(Some(sdk)) => {
                with(udid, |open| open.expo_go = Some((sdk, ExpoGo::Missing)));
                return;
            }
            Err(_) => return,
        }
    }
    let _ = show(udid, target, true).await;
}

/// Looks at the project's server until its simulator shows something else.
async fn watch(udid: String, generation: u64) {
    let mut silent = 0;
    loop {
        tokio::time::sleep(LOOK_EVERY).await;
        let Some((machine, target)) = with(&udid, |open| {
            (open.generation == generation).then(|| (open.machine.clone(), open.target.clone()))
        })
        .flatten() else {
            // Its port may have been opened again after it was let go.
            keep(|_| true);
            return;
        };
        let answering = bring(&machine, target.port).await.is_ok() && answers(target.port).await;
        silent = if answering { silent } else { silent + 1 };
        let ready = with(&udid, |open| {
            if open.generation != generation {
                return false;
            }
            // One missed look is not a stopped server.
            open.answering = answering || (open.answering && silent < SILENT_LOOKS);
            open.expo_go.is_none()
        });
        if answering {
            if silent >= SILENT_LOOKS && ready == Some(true) {
                open_again(&udid, &target).await;
            }
            silent = 0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_machines_own_links_come_through_this_mac() {
        let own = |url: &str| target(url).map(|target| (target.port, target.url, target.expo));
        assert_eq!(
            own("exp://localhost:41000/--/pagar?x=1"),
            Some((41000, "exp://127.0.0.1:41000/--/pagar?x=1".into(), true))
        );
        // The address Expo prints is the machine's.
        assert_eq!(
            own("exp://10.0.0.7:8081"),
            Some((8081, "exp://127.0.0.1:8081".into(), true))
        );
        assert_eq!(
            own("http://localhost:3000/a"),
            Some((3000, "http://127.0.0.1:3000/a".into(), false))
        );
        for url in [
            "https://example.com",
            "http://10.0.0.7:3000",
            "exp://u.expo.dev/update/1",
            "meuapp://tela",
            "não é link",
        ] {
            assert_eq!(own(url), None, "{url}");
        }
    }

    #[test]
    fn a_simulator_still_starting_is_asked_again() {
        let mut left = 1;
        let opened = insist(Duration::from_secs(5), || match left {
            0 => Ok(()),
            _ => {
                left -= 1;
                Err("Operation timed out".into())
            }
        });
        assert_eq!(opened, Ok(()));
        // Any other refusal is said at once, and the wait ends.
        assert!(insist(Duration::from_secs(5), || Err("no app".into())).is_err());
        assert!(insist(Duration::ZERO, || Err("timed out".into())).is_err());
    }

    #[test]
    fn the_panel_reads_a_project_until_its_simulator_is_let_go() {
        let udid = "PANEL-TEST";
        projects().lock().unwrap().by_udid.insert(
            udid.into(),
            Open {
                machine: "m-1".into(),
                target: target("exp://localhost:8081").unwrap(),
                answering: true,
                expo_go: Some((54, ExpoGo::Missing)),
                waiting: None,
                generation: 0,
            },
        );
        let project = shown(udid).unwrap();
        assert_eq!((project.port, project.answering), (8081, true));
        assert_eq!(project.expo_go, Some(ExpoGo::Missing));
        answer_expo_go(udid, false);
        assert_eq!(shown(udid).unwrap().expo_go, None, "Agora não");
        keep(|held| held != udid);
        assert_eq!(shown(udid), None);
    }
}
