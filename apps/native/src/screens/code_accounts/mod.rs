//! Signing in to a code account (`docs/mockups/contas-de-codigo.html`,
//! screens 3 and 4, local), on this Mac or on a machine: Settings →
//! "Contas de código", "Preparar a máquina" and the task's Detalhes open
//! the same sheets.

pub(crate) mod parts;
mod sign_in;
mod sign_in_view;

pub(crate) use sign_in::{Ask, CodeSignIn, CodeSignInEvent, words};

/// Which computer keeps the account.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Where {
    ThisMac,
    /// The machine's name.
    Machine(String),
}

impl Where {
    /// "Neste Mac", "Na VPS Exemplo".
    pub(crate) fn at(&self) -> String {
        match self {
            Where::ThisMac => "Neste Mac".into(),
            Where::Machine(name) => format!("Na {name}"),
        }
    }

    /// "Este Mac", "A VPS Exemplo".
    pub(crate) fn itself(&self) -> String {
        match self {
            Where::ThisMac => "Este Mac".into(),
            Where::Machine(name) => format!("A {name}"),
        }
    }
}
