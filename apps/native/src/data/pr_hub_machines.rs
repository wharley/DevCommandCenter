//! The pull requests of the projects only a machine has, in this computer's
//! Pull Requests: what its Reviewer wrote waits there for the person's
//! "Enviar". Each one keeps its machine in its root (`machines::machine_path`),
//! so whatever is done to it goes to the computer that has the checkout
//! (`DesktopApi::of_item`).

use std::collections::HashSet;

use super::desktop_api::DesktopApi;
use super::machine_lists::{self, Reach};
use super::machines::{machine_of_path, machine_path};
use super::pr_hub::{Item, List, Warning};
use super::repository_places::{self, RepositoryPlace};
use super::task_place::TaskPlace;

/// `item` of `machine`, as this app names it.
fn marked(machine: &str, mut item: Item) -> Item {
    // The same folder may be on two machines.
    item.id = format!("{}@{machine}", item.id);
    item.repository_root = machine_path(machine, &item.repository_root);
    item
}

/// The repositories only `machine` has, of `places`.
fn only_there(places: &[RepositoryPlace], machine: &str) -> HashSet<String> {
    let has = |place: Option<&str>| -> HashSet<String> {
        places
            .iter()
            .filter(|known| known.machine.as_deref() == place)
            .map(|known| known.repository.clone())
            .collect()
    };
    let here = has(None);
    has(Some(machine)).difference(&here).cloned().collect()
}

/// The repository of a pull request's link (`…/owner/name/pull/12`).
fn repository_of(url: &str) -> Option<String> {
    let (repository, _) = url.split_once("/pull/")?;
    dcc_core::domain::repository::github_slug(repository)
}

/// Adds to `list` what only the machines have. A machine asks its forge
/// only when it has a project this computer does not. Off the UI thread.
pub fn add(api: &DesktopApi, list: &mut List) {
    if cfg!(test) {
        return;
    }
    let here = match dcc_server::task_list::read(&super::loader::database_path()) {
        Ok(here) => here,
        Err(error) => return eprintln!("[dcc-native] projects unreadable: {error}"),
    };
    let mut places = repository_places::of_lists(&[here]);
    let machines: Vec<_> = machine_lists::current()
        .into_iter()
        .filter(|machine| machine.reach == Reach::Online)
        // An older one keeps its pull requests to itself.
        .filter(|machine| {
            let care = machine.list.care.as_ref();
            care.is_some_and(|care| care.works_alone)
        })
        .collect();
    for machine in &machines {
        let theirs = repository_places::of_lists(std::slice::from_ref(&machine.list));
        places.extend(theirs.into_iter().map(|place| RepositoryPlace {
            machine: Some(machine.machine.clone()),
            ..place
        }));
    }
    let mut taken: HashSet<String> = HashSet::new();
    for machine in &machines {
        let mut wanted = only_there(&places, &machine.machine);
        wanted.retain(|repository| !taken.contains(repository));
        if wanted.is_empty() {
            continue;
        }
        match api.on_machine(&machine.machine).pr_hub_list() {
            Ok(there) => {
                take(list, &machine.machine, there, &wanted);
                taken.extend(wanted);
            }
            Err(error) => list.warnings.push(Warning {
                repository_name: machine.name.clone(),
                message: error.to_string(),
            }),
        }
    }
}

fn take(list: &mut List, machine: &str, there: List, wanted: &HashSet<String>) {
    list.items.extend(
        there
            .items
            .into_iter()
            .filter(|item| repository_of(&item.url).is_some_and(|name| wanted.contains(&name)))
            .map(|item| marked(machine, item)),
    );
}

impl DesktopApi {
    /// The computer that has `item`'s checkout, and its folder there.
    pub fn of_item(&self, item: &Item) -> (Self, String) {
        match TaskPlace::of(&item.repository_root, None) {
            Some(TaskPlace {
                machine: Some(machine),
                root,
                ..
            }) => (self.on_machine(&machine), root),
            _ => (self.clone(), item.repository_root.clone()),
        }
    }
}

/// The machine whose checkout `item` is of; none for this computer's.
pub fn machine_of_item(item: &Item) -> Option<String> {
    machine_of_path(&item.repository_root)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place(machine: Option<&str>, repository: &str) -> RepositoryPlace {
        RepositoryPlace {
            machine: machine.map(str::to_string),
            project_id: "p".into(),
            repository: repository.into(),
            name: "p".into(),
        }
    }

    fn item(url: &str) -> Item {
        Item {
            id: "github:github.com:/root/site:3".into(),
            repository_root: "/root/site".into(),
            url: url.into(),
            ..Item::default()
        }
    }

    #[test]
    fn only_what_this_computer_does_not_have_comes_from_a_machine() {
        let places = [
            place(None, "acme/app"),
            place(Some("vps"), "acme/app"),
            place(Some("vps"), "acme/site"),
            place(Some("casa"), "acme/other"),
        ];
        let wanted = only_there(&places, "vps");
        assert_eq!(wanted, HashSet::from(["acme/site".to_string()]));
        let mut list = List::default();
        let there = List {
            items: vec![
                item("https://github.com/Acme/Site/pull/3"),
                item("https://github.com/acme/app/pull/9"),
            ],
            ..List::default()
        };
        take(&mut list, "vps", there, &wanted);
        assert_eq!(list.items.len(), 1);
        let taken = &list.items[0];
        assert!(taken.id.ends_with("@vps"));
        assert_eq!(machine_of_item(taken).as_deref(), Some("vps"));
        // What is done to it goes there, by its folder there.
        let (api, root) = DesktopApi::new(1, "k").of_item(taken);
        assert_eq!((api.machine(), root.as_str()), (Some("vps"), "/root/site"));
        let here = item("https://github.com/acme/site/pull/3");
        assert_eq!(DesktopApi::new(1, "k").of_item(&here).0.machine(), None);
    }
}
