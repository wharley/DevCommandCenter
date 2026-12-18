//! The paired machines' names and whether each answers, as the last read of
//! `/api/v1/machines` said (Máquinas, and the sidebar's health look every
//! 30 s): what a task of a machine shows of where it runs, in its row, its
//! top bar, its column and its terminal (`docs/mockups/tarefa-na-maquina.html`,
//! local). This computer's tasks show none of it.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{LazyLock, RwLock};

use super::machines::Machine;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    pub name: String,
    pub connected: bool,
}

static PLACES: LazyLock<RwLock<HashMap<String, Place>>> =
    LazyLock::new(|| RwLock::new(HashMap::new()));

/// Goes up each time a read changes what is kept, so a screen drawn before
/// the first read (the sidebar at launch) knows to draw again.
static GENERATION: AtomicU64 = AtomicU64::new(0);

pub fn generation() -> u64 {
    GENERATION.load(Ordering::Relaxed)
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
    let place = PLACES
        .read()
        .ok()
        .and_then(|kept| kept.get(&id).cloned())
        .map(|place| Place {
            name: if place.name.is_empty() {
                "Máquina".into()
            } else {
                place.name
            },
            ..place
        })
        .unwrap_or(Place {
            name: "Máquina".into(),
            connected: true,
        });
    Some((id, place))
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
}
