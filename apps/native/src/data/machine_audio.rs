//! "Entender áudio anexado" on a machine (`docs/mockups/
//! audio-na-maquina.html`, local): how far it got, as the machine answers
//! in `/api/v1/machine/prepare`, and the words of its row in "Preparar a
//! VPS". A machine whose DCC says nothing of it shows no row.

use serde::Deserialize;

use super::machines::Machine;
use super::remote_access::parse_time;

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", tag = "state")]
pub enum AudioStep {
    Missing,
    Waiting,
    Installing { percent: u8 },
    Installed,
    Failed { message: String },
}

impl AudioStep {
    pub fn running(&self) -> bool {
        matches!(self, AudioStep::Waiting | AudioStep::Installing { .. })
    }

    /// The row's title and what is under it.
    pub fn words(&self, machine: &str) -> (&'static str, String) {
        match self {
            AudioStep::Missing => ("Entender áudio anexado", "Falta instalar · 600 MB".into()),
            AudioStep::Waiting => (
                "Instalando a transcrição de áudio",
                "Na fila, depois dos agentes".into(),
            ),
            AudioStep::Installing { percent: 100.. } => (
                "Instalando a transcrição de áudio",
                "Testando na máquina".into(),
            ),
            AudioStep::Installing { percent } => (
                "Instalando a transcrição de áudio",
                format!("Baixando 600 MB · {percent}%"),
            ),
            AudioStep::Installed => (
                "Entende áudio anexado",
                format!("WhatsApp e gravações · transcreve na própria {machine}"),
            ),
            AudioStep::Failed { message } => ("O áudio não instalou", message.clone()),
        }
    }
}

/// A machine that has just come in gets it on its own, with its agents; one
/// already in use waits for "Instalar".
pub fn comes_with(machine: &Machine, now: chrono::DateTime<chrono::Utc>) -> bool {
    parse_time(&machine.created_at).is_some_and(|at| now - at < chrono::Duration::hours(24))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_row_says_what_the_mockup_says() {
        let words = |step: AudioStep| step.words("VPS");
        assert_eq!(
            words(AudioStep::Missing),
            ("Entender áudio anexado", "Falta instalar · 600 MB".into())
        );
        assert_eq!(
            words(AudioStep::Installing { percent: 42 }).1,
            "Baixando 600 MB · 42%"
        );
        assert_eq!(
            words(AudioStep::Installing { percent: 100 }).1,
            "Testando na máquina"
        );
        assert_eq!(
            words(AudioStep::Installed),
            (
                "Entende áudio anexado",
                "WhatsApp e gravações · transcreve na própria VPS".into()
            )
        );
        let failed = AudioStep::Failed {
            message: "O download parou no meio".into(),
        };
        assert_eq!(words(failed).0, "O áudio não instalou");
    }

    #[test]
    fn only_a_machine_that_just_came_in_downloads_without_a_click() {
        let now = parse_time("2026-12-19 12:00:00").unwrap();
        let machine = |created_at: &str| Machine {
            created_at: created_at.into(),
            ..Machine::default()
        };
        assert!(comes_with(&machine("2026-12-19 11:50:00"), now));
        assert!(!comes_with(&machine("2026-12-17 14:17:00"), now));
        assert!(!comes_with(&machine("x"), now));
    }
}
