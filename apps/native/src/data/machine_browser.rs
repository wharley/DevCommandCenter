//! "Navegador das tarefas" in "Preparar a VPS" (`docs/mockups/
//! navegador-liberar.html`, local): whether the machine's own browser can
//! start sandboxed, as it answers in `/api/v1/machine/prepare`, and
//! "Liberar", which this Mac does over SSH as the machine's administrator
//! (`POST /api/v1/machines/:id/browser/allow`). A machine whose DCC says
//! nothing of it shows no row.

use crate::i18n::{heard, say, say_with};
use serde::Deserialize;
use serde_json::{Value, json};

use super::desktop_api::{ApiError, DesktopApi, encode};

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", tag = "state")]
pub enum BrowserStep {
    /// The administrator must allow its sandbox once ("Liberar").
    NeedsAdmin,
    /// Allowed, not downloaded yet.
    Missing,
    Waiting,
    Installing {
        /// Of the download; 100 while it is tried out.
        percent: u8,
    },
    /// Downloaded and it opened a page inside its sandbox.
    Ready,
    Failed {
        message: String,
    },
}

impl BrowserStep {
    pub fn running(&self) -> bool {
        matches!(self, BrowserStep::Waiting | BrowserStep::Installing { .. })
    }
}

/// The download, as the row says it (`machine_browser_install` there).
const SIZE: &str = "132 MB";

/// What this Mac is doing about it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Allow {
    #[default]
    Idle,
    /// Entering as this administrator.
    Allowing {
        user: String,
    },
    /// The machine refused the login: this Mac's key, or the password typed.
    AsksPassword {
        user: String,
        typed: bool,
    },
    Failed(String),
}

/// How the row looks, in the mockups' states (`navegador-liberar.html`,
/// then `navegador-baixar.html`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    Todo,
    Running,
    Done,
}

/// The row's mark, title and what is under it.
pub fn words(machine: &str, step: &BrowserStep, allow: &Allow) -> (Look, String, String) {
    match (step, allow) {
        (BrowserStep::Ready, _) => (
            Look::Done,
            say("machines.browser.title"),
            say_with("machines.browser.ready", &[("machine", &machine)]),
        ),
        (BrowserStep::NeedsAdmin, Allow::Allowing { user }) => (
            Look::Running,
            say("machines.browser.allowing"),
            say_with(
                "machines.browser.signingIn",
                &[("machine", &machine), ("user", &user)],
            ),
        ),
        (BrowserStep::NeedsAdmin, Allow::AsksPassword { user, typed }) => (
            Look::Todo,
            say("machines.browser.title"),
            if *typed {
                say_with("machines.browser.badPassword", &[("user", &user)])
            } else {
                say_with("machines.browser.badKey", &[("user", &user)])
            },
        ),
        (BrowserStep::NeedsAdmin, Allow::Failed(why)) => {
            (Look::Todo, say("machines.browser.notAllowed"), heard(why))
        }
        (BrowserStep::NeedsAdmin, Allow::Idle) => (
            Look::Todo,
            say("machines.browser.title"),
            say("machines.browser.allowOnce"),
        ),
        (BrowserStep::Missing, _) => (
            Look::Todo,
            say("machines.browser.title"),
            say_with("machines.browser.missing", &[("size", &SIZE)]),
        ),
        (BrowserStep::Waiting, _) => (
            Look::Running,
            say("machines.browser.installing"),
            say("machines.common.queued"),
        ),
        (BrowserStep::Installing { percent: 100.. }, _) => (
            Look::Running,
            say("machines.browser.installing"),
            say("machines.common.testing"),
        ),
        (BrowserStep::Installing { percent }, _) => (
            Look::Running,
            say("machines.browser.installing"),
            say_with(
                "machines.browser.downloading",
                &[("size", &SIZE), ("percent", &percent)],
            ),
        ),
        (BrowserStep::Failed { message }, _) => {
            (Look::Todo, say("machines.browser.failed"), heard(message))
        }
    }
}

/// What a refused "Liberar" as `user` means for the row.
pub fn after_refusal(error: &ApiError, user: &str, typed: bool) -> Allow {
    match error {
        ApiError::Refused { code, .. } if code == "admin_denied" => Allow::AsksPassword {
            user: user.to_string(),
            typed,
        },
        ApiError::Refused { message, .. } => Allow::Failed(message.clone()),
        // Its reason is long ("a máquina não respondeu (…)"): the row says
        // it in a line.
        ApiError::TimedOut => Allow::Failed(say("machines.browser.slow")),
        _ => Allow::Failed(say("machines.browser.noEntry")),
    }
}

fn body(user: Option<&str>, password: Option<&str>) -> Value {
    let mut body = json!({});
    if let Some(user) = user.map(str::trim).filter(|user| !user.is_empty()) {
        body["user"] = json!(user);
    }
    if let Some(password) = password.filter(|secret| !secret.is_empty()) {
        body["password"] = json!(password);
    }
    body
}

impl DesktopApi {
    /// On this Mac's own API: it enters the machine as `user` (`root`
    /// unless told), with its keys unless a password is given.
    pub fn allow_machine_browser(
        &self,
        id: &str,
        user: Option<&str>,
        password: Option<&str>,
    ) -> Result<(), ApiError> {
        self.request_waiting(
            "POST",
            &format!("/api/v1/machines/{}/browser/allow", encode(id)),
            Some(&body(user, password)),
            std::time::Duration::from_secs(90),
        )
        .map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_row_says_what_the_mockup_says() {
        let words = |step, allow: Allow| words("VPS", &step, &allow);
        assert_eq!(
            words(BrowserStep::NeedsAdmin, Allow::Idle),
            (
                Look::Todo,
                "Navegador das tarefas".to_string(),
                "Liberar uma vez como administrador".into()
            )
        );
        let root = || "root".to_string();
        assert_eq!(
            words(BrowserStep::NeedsAdmin, Allow::Allowing { user: root() }),
            (
                Look::Running,
                "Liberando o navegador".to_string(),
                "Entrando na VPS como root…".into()
            )
        );
        let asks = |typed| Allow::AsksPassword {
            user: root(),
            typed,
        };
        assert_eq!(
            words(BrowserStep::NeedsAdmin, asks(false)).2,
            "Não aceitou a chave deste Mac como root"
        );
        assert_eq!(
            words(BrowserStep::NeedsAdmin, asks(true)).2,
            "Não aceitou essa senha de root"
        );
        assert_eq!(
            words(BrowserStep::Ready, Allow::Idle),
            (
                Look::Done,
                "Navegador das tarefas".to_string(),
                "Abre sites e o localhost na VPS".into()
            )
        );
        let failed = Allow::Failed("Esse usuário não é administrador da máquina.".into());
        assert_eq!(
            words(BrowserStep::NeedsAdmin, failed).1,
            "Navegador não liberado"
        );
    }

    #[test]
    fn the_download_says_what_its_mockup_says() {
        let words = |step| words("VPS Hostinger", &step, &Allow::Idle);
        assert_eq!(
            words(BrowserStep::Installing { percent: 42 }),
            (
                Look::Running,
                "Instalando o navegador".to_string(),
                "Baixando 132 MB · 42%".into()
            )
        );
        assert_eq!(
            words(BrowserStep::Installing { percent: 100 }).2,
            "Testando na máquina"
        );
        assert_eq!(words(BrowserStep::Waiting).2, "Na fila, depois dos agentes");
        assert_eq!(
            words(BrowserStep::Missing),
            (
                Look::Todo,
                "Navegador das tarefas".to_string(),
                "Falta instalar · 132 MB".into()
            )
        );
        let failed = BrowserStep::Failed {
            message: "A proteção do navegador não está liberada nesta máquina".into(),
        };
        assert_eq!(
            words(failed),
            (
                Look::Todo,
                "O navegador não instalou".to_string(),
                "A proteção do navegador não está liberada nesta máquina".into()
            )
        );
        assert_eq!(
            words(BrowserStep::Ready).2,
            "Abre sites e o localhost na VPS Hostinger"
        );
    }

    #[test]
    fn only_a_refused_login_asks_for_the_password() {
        let refused = |code: &str| ApiError::Refused {
            code: code.into(),
            message: "não".into(),
            target: None,
            report: None,
        };
        assert_eq!(
            after_refusal(&refused("admin_denied"), "root", false),
            Allow::AsksPassword {
                user: "root".into(),
                typed: false
            }
        );
        assert_eq!(
            after_refusal(&refused("not_allowed"), "root", false),
            Allow::Failed("não".into())
        );
    }

    #[test]
    fn an_empty_field_is_left_to_the_machine() {
        assert_eq!(body(None, None), json!({}));
        assert_eq!(body(Some(" "), Some("")), json!({}));
        assert_eq!(
            body(Some("ubuntu"), Some("s")),
            json!({ "user": "ubuntu", "password": "s" })
        );
    }

    #[test]
    fn the_machine_says_it_by_its_state() {
        let step: BrowserStep = serde_json::from_value(json!({ "state": "needsAdmin" })).unwrap();
        assert_eq!(step, BrowserStep::NeedsAdmin);
        let step: BrowserStep =
            serde_json::from_value(json!({ "state": "installing", "percent": 42 })).unwrap();
        assert!(step.running());
        let step: BrowserStep = serde_json::from_value(
            json!({ "state": "failed", "message": "O download parou no meio" }),
        )
        .unwrap();
        assert!(!step.running());
    }
}
