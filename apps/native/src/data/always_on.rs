//! "Sempre ligados" of a machine (`/api/v1/machine/always-on`,
//! `dcc_server::always_on`): the tunnels and services it keeps up for its
//! tasks. Asked of a machine's DCC through `on_machine`; one older than it
//! answers 404 and the card does not show.

use crate::i18n::{say, say_with};
use dcc_infra::always_on::aws_profile::Access;
use serde::Deserialize;
use serde_json::json;

use super::desktop_api::{ApiError, DesktopApi, encode};

const PATH: &str = "/api/v1/machine/always-on";

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", tag = "state")]
pub enum State {
    Off,
    Installing,
    Starting,
    Up {
        since: i64,
    },
    Retrying {
        attempt: u32,
        #[serde(default)]
        fell: bool,
    },
    SignIn {
        #[serde(default)]
        first: bool,
    },
    Key {
        message: String,
    },
    PortBusy,
    Failed {
        message: String,
    },
}

impl State {
    /// On its way: read again sooner.
    pub fn moving(&self) -> bool {
        matches!(
            self,
            State::Installing | State::Starting | State::Retrying { .. }
        )
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    pub id: String,
    pub name: String,
    pub command: String,
    pub port: u16,
    pub access: Option<String>,
    #[serde(flatten)]
    pub state: State,
}

/// "O que esse comando precisa" on the machine, as it is now.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Checked {
    /// Who has the port: another item's name, or "" for another program.
    pub port_taken: Option<String>,
    pub missing: Option<String>,
    pub aws: Option<AwsChecked>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AwsChecked {
    pub installed: bool,
    pub access: Option<String>,
}

pub struct Wanted {
    pub id: Option<String>,
    pub name: String,
    pub command: String,
    pub port: u16,
    pub access: Option<Access>,
}

fn parsed<T: serde::de::DeserializeOwned>(value: serde_json::Value) -> Result<T, ApiError> {
    serde_json::from_value(value).map_err(|error| ApiError::Failed(error.to_string()))
}

/// "2 h", "3 dias": since `since`, in Unix seconds.
pub fn lasting(since: i64, now: i64) -> String {
    let minutes = (now - since).max(0) / 60;
    match minutes {
        0 => say("machines.common.underMinute"),
        1..60 => format!("{minutes} min"),
        60..1440 => format!("{} h", minutes / 60),
        1440..2880 => say("machines.common.oneDay"),
        _ => say_with("machines.common.days", &[("days", &(minutes / 1440))]),
    }
}

impl DesktopApi {
    pub fn always_on(&self) -> Result<Vec<Item>, ApiError> {
        #[derive(Deserialize)]
        struct List {
            items: Vec<Item>,
        }
        parsed::<List>(self.get(PATH)?).map(|list| list.items)
    }

    pub fn always_on_check(
        &self,
        id: Option<&str>,
        command: &str,
        port: Option<u16>,
    ) -> Result<Checked, ApiError> {
        parsed(self.post(
            &format!("{PATH}/check"),
            &json!({ "id": id, "command": command, "port": port }),
        )?)
    }

    /// Keeps it on the machine and turns it on.
    pub fn always_on_save(&self, wanted: &Wanted) -> Result<Item, ApiError> {
        parsed(self.request_waiting(
            "POST",
            PATH,
            Some(&json!({
                "id": wanted.id,
                "name": wanted.name,
                "command": wanted.command,
                "port": wanted.port,
                "access": wanted.access,
            })),
            std::time::Duration::from_secs(30),
        )?)
    }

    pub fn always_on_turn(&self, id: &str, on: bool) -> Result<Item, ApiError> {
        let to = if on { "on" } else { "off" };
        parsed(self.request_waiting(
            "POST",
            &format!("{PATH}/{}/{to}", encode(id)),
            Some(&json!({})),
            std::time::Duration::from_secs(30),
        )?)
    }

    pub fn always_on_remove(&self, id: &str) -> Result<(), ApiError> {
        self.request_waiting(
            "POST",
            &format!("{PATH}/{}/remove", encode(id)),
            Some(&json!({})),
            std::time::Duration::from_secs(30),
        )
        .map(|_| ())
    }

    pub fn always_on_output(&self, id: &str) -> Result<Vec<String>, ApiError> {
        #[derive(Deserialize)]
        struct Output {
            lines: Vec<String>,
        }
        parsed::<Output>(self.get(&format!("{PATH}/{}/output", encode(id)))?)
            .map(|output| output.lines)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_each_state_the_machine_answers() {
        let read = |state: serde_json::Value| -> State {
            let mut item = json!({ "id": "a", "name": "Banco", "command": "x", "port": 5544,
                "access": null });
            item.as_object_mut()
                .unwrap()
                .extend(state.as_object().unwrap().clone());
            serde_json::from_value::<Item>(item).unwrap().state
        };
        assert_eq!(read(json!({ "state": "off" })), State::Off);
        assert_eq!(
            read(json!({ "state": "up", "since": 7 })),
            State::Up { since: 7 }
        );
        assert_eq!(
            read(json!({ "state": "retrying", "attempt": 2, "fell": true })),
            State::Retrying {
                attempt: 2,
                fell: true
            }
        );
        assert_eq!(read(json!({ "state": "portBusy" })), State::PortBusy);
        assert!(!read(json!({ "state": "signIn", "first": false })).moving());
    }

    #[test]
    fn how_long_it_answers_reads_short() {
        assert_eq!(lasting(0, 30), "menos de 1 min");
        assert_eq!(lasting(0, 59 * 60), "59 min");
        assert_eq!(lasting(0, 2 * 3600 + 10), "2 h");
        assert_eq!(lasting(0, 30 * 3600), "1 dia");
        assert_eq!(lasting(0, 80 * 3600), "3 dias");
    }
}
