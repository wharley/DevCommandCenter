//! The paired machines' names and whether each answers, as the last read of
//! `/api/v1/machines` said (Máquinas, and the sidebar's health look every
//! 30 s): what a task of a machine shows of where it runs, in its row, its
//! top bar, its column and its terminal (`docs/mockups/tarefa-na-maquina.html`,
//! local). This computer's tasks show none of it.

use crate::i18n::say;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{LazyLock, RwLock};

use super::machine_lists::Reach;
use super::machines::Machine;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    pub name: String,
    pub connected: bool,
    /// Not answering, and being tried again right now ("Conectando…").
    pub connecting: bool,
}

static PLACES: LazyLock<RwLock<HashMap<String, Place>>> =
    LazyLock::new(|| RwLock::new(HashMap::new()));

/// Goes up each time a read changes what is kept, so a screen drawn before
/// the first read (the sidebar at launch) knows to draw again.
static GENERATION: AtomicU64 = AtomicU64::new(0);

pub fn generation() -> u64 {
    GENERATION.load(Ordering::Relaxed)
}

/// Whether a machine answers changed outside a read of the list (the task
/// list's follower, `machine_lists`): the screens draw again.
pub fn reach_changed() {
    GENERATION.fetch_add(1, Ordering::Relaxed);
}

/// A list was read since the app opened (none when its server was not up
/// yet at the first look).
static READ: AtomicBool = AtomicBool::new(false);

pub fn read_once() -> bool {
    READ.load(Ordering::Relaxed)
}

/// Kept from a read of the list.
pub fn remember(machines: &[Machine]) {
    READ.store(true, Ordering::Relaxed);
    let places = machines
        .iter()
        .map(|machine| {
            (
                machine.id.clone(),
                Place {
                    name: machine.name.trim().to_string(),
                    connected: machine.connected,
                    connecting: false,
                },
            )
        })
        .collect();
    if let Ok(mut kept) = PLACES.write()
        && *kept != places
    {
        *kept = places;
        GENERATION.fetch_add(1, Ordering::Relaxed);
    }
}

/// The machine a task path runs on, as last read. A machine not read yet
/// is "Máquina", taken as answering.
pub fn of_path(path: &str) -> Option<(String, Place)> {
    let id = super::task_place::TaskPlace::machine_of(path)?;
    let place = of_machine(&id);
    Some((id, place))
}

/// A machine by its id, as last read.
pub fn of_machine(id: &str) -> Place {
    let place = PLACES
        .read()
        .ok()
        .and_then(|kept| kept.get(id).cloned())
        .map(|place| Place {
            name: if place.name.is_empty() {
                say("machines.common.machine")
            } else {
                place.name
            },
            ..place
        })
        .unwrap_or(Place {
            name: say("machines.common.machine"),
            connected: true,
            connecting: false,
        });
    with_reach(place, super::machine_lists::reach(id))
}

/// What the task list's follower of the machine says last: it read the
/// list (answering), it could not (away), or it is trying again.
fn with_reach(place: Place, reach: Option<Reach>) -> Place {
    match reach {
        Some(Reach::Online) => Place {
            connected: true,
            connecting: false,
            ..place
        },
        Some(Reach::Away) => Place {
            connected: false,
            connecting: false,
            ..place
        },
        // The link may still be up: only a machine that is not is
        // "Conectando…".
        Some(Reach::Connecting) => Place {
            connecting: !place.connected,
            connected: place.connected,
            ..place
        },
        None => place,
    }
}

/// A machine's name made short for a list row: its first word
/// ("VPS Hostinger" → "VPS").
pub fn short(name: &str) -> String {
    name.split_whitespace()
        .next()
        .map(|word| word.chars().take(14).collect())
        .unwrap_or_default()
}

/// A paired machine did not answer at the last read: read again even
/// with the app behind, so its tasks do not stay "off" once it is back
/// (at launch the link to it is still coming up).
pub fn any_silent() -> bool {
    PLACES
        .read()
        .map(|kept| kept.values().any(|place| !place.connected))
        .unwrap_or(false)
}

/// The paired machines that answer, by name.
pub fn connected() -> Vec<(String, String)> {
    let mut list: Vec<(String, String)> = PLACES
        .read()
        .map(|kept| {
            kept.iter()
                .filter(|(_, place)| place.connected)
                .map(|(id, place)| (id.clone(), place.name.clone()))
                .collect()
        })
        .unwrap_or_default();
    list.sort_by(|a, b| a.1.cmp(&b.1));
    list
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_machine_task_knows_where_it_runs() {
        remember(&[Machine {
            id: "m-places".into(),
            name: "VPS Hostinger".into(),
            connected: false,
            ..Default::default()
        }]);
        let (id, place) = of_path("dcc-machine://m-places/home/dcc/app").unwrap();
        assert_eq!(id, "m-places");
        assert_eq!(place.name, "VPS Hostinger");
        assert!(!place.connected);
        assert_eq!(of_path("/Users/me/app"), None);
        assert_eq!(short("VPS Hostinger"), "VPS");
        let unknown = of_path("dcc-machine://m-unknown/x").unwrap().1;
        assert_eq!(unknown.name, "Máquina");
    }

    #[test]
    fn the_list_says_whether_a_machine_answers() {
        let up = Place {
            name: "VPS".into(),
            connected: true,
            connecting: false,
        };
        let down = Place {
            connected: false,
            ..up.clone()
        };
        let away = with_reach(up.clone(), Some(Reach::Away));
        assert!(!away.connected && !away.connecting);
        let back = with_reach(down.clone(), Some(Reach::Online));
        assert!(back.connected && !back.connecting);
        let trying = with_reach(down.clone(), Some(Reach::Connecting));
        assert!(!trying.connected && trying.connecting);
        // At launch, its link already up: nothing to say yet.
        assert_eq!(with_reach(up.clone(), Some(Reach::Connecting)), up);
        assert_eq!(with_reach(down.clone(), None), down);
    }
}
