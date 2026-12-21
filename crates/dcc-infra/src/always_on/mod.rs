//! "Sempre ligados" (`docs/mockups/sempre-ligados-na-maquina.html`, local):
//! the tunnels and services a machine keeps up for its tasks. The server
//! runs them (`dcc-server` `always_on`); here is what both ends read of a
//! pasted command, the AWS access that travels with it, and what each turn's
//! agent is told is up.

pub mod aws_profile;
pub mod command;

use std::sync::RwLock;

use serde::{Deserialize, Serialize};

/// How one of them is, for a task that uses it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Health {
    /// Its port answers.
    Up,
    /// Being turned on, or on again after it fell.
    Coming,
    /// Only the person can put it back (an expired AWS access…).
    NeedsPerson,
}

/// One that is on, by the name the person gave it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Shown {
    pub name: String,
    pub port: u16,
    pub health: Health,
}

static SHOWN: RwLock<Vec<Shown>> = RwLock::new(Vec::new());

/// Kept by the server at each change, for the task list and the agents.
pub fn set_shown(shown: Vec<Shown>) {
    if let Ok(mut kept) = SHOWN.write() {
        *kept = shown;
    }
}

pub fn shown() -> Vec<Shown> {
    SHOWN.read().map(|kept| kept.clone()).unwrap_or_default()
}

/// What each turn's instructions say of them; `None` with none on.
pub fn instructions() -> Option<String> {
    say(&shown())
}

fn say(shown: &[Shown]) -> Option<String> {
    if shown.is_empty() {
        return None;
    }
    let lines: Vec<String> = shown
        .iter()
        .map(|item| {
            let name = item.name.replace(['"', '\n', '\r'], " ");
            let how = match item.health {
                Health::Up => "answering",
                Health::Coming => "not answering yet, DCC is reconnecting it",
                Health::NeedsPerson => {
                    "down, and only the user can put it back, in DCC under Máquinas"
                }
            };
            format!("- \"{name}\" at 127.0.0.1:{}: {how}.", item.port)
        })
        .collect();
    Some(format!(
        "[DCC always on] This machine keeps these tunnels and services up for its tasks:\n{}\n\
         Use one only if the task needs it, and do not start another tunnel to the same place. \
         If one is down, say that the tunnel is down instead of concluding that the service \
         behind it refused.",
        lines.join("\n")
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_agent_is_told_what_is_up_and_what_fell() {
        assert_eq!(say(&[]), None);
        let item = |name: &str, port, health| Shown {
            name: name.into(),
            port,
            health,
        };
        let said = say(&[
            item("Banco de \"produção\"\nx", 5544, Health::Up),
            item("Fila", 5545, Health::NeedsPerson),
        ])
        .unwrap();
        assert!(said.contains("- \"Banco de  produção  x\" at 127.0.0.1:5544: answering."));
        assert!(said.contains("- \"Fila\" at 127.0.0.1:5545: down"));
    }
}
