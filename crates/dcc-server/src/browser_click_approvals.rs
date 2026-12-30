//! A click that sends, pays, publishes or deletes waits for the person,
//! even with the agent's control on (Tucano's `risky()`): the native app's
//! approval card shows it beside the Browser's open requests (the same
//! stream, `kind: "click"`), and "Permitir clique" or "Negar" answers it.
//! Without the native app listening nobody can answer, so the agent hears
//! at once that the person must click it. An allowed click is good for
//! one click: if it fails before running (a stale anchor), the agent's
//! retry on the same page and label does not ask twice; once it runs
//! (`spent`), the next one asks again.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex, OnceLock},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use serde::Serialize;
use tokio::{sync::oneshot, time::timeout};
use uuid::Uuid;

/// Long enough to look and answer; silence is no.
pub const CLICK_APPROVAL_TTL: Duration = Duration::from_secs(2 * 60);
/// An allowed click that has not run yet covers its retry this long.
const ALLOWED_FOR: Duration = Duration::from_secs(2 * 60);
const MAX_PENDING: usize = 16;
const MAX_LABEL_CHARS: usize = 120;

/// Single words that make a click consequential, accents and case aside.
const RISKY_WORDS: &[&str] = &[
    // pt-BR
    "comprar",
    "compre",
    "pagar",
    "pague",
    "pagamento",
    "assinar",
    "assine",
    "contratar",
    "doar",
    "enviar",
    "envie",
    "publicar",
    "publique",
    "postar",
    "apagar",
    "excluir",
    "deletar",
    "remover",
    "transferir",
    "checkout",
    // en
    "buy",
    "purchase",
    "pay",
    "subscribe",
    "donate",
    "send",
    "submit",
    "publish",
    "post",
    "tweet",
    "delete",
    "remove",
    "transfer",
];
/// Phrases a single word would miss.
const RISKY_PHRASES: &[&str] = &[
    "finalizar pedido",
    "finalizar compra",
    "fechar pedido",
    "confirmar pedido",
    "confirmar pagamento",
    "place order",
    "check out",
    "order now",
    "confirm payment",
    "confirm order",
];

/// Whether clicking a control named `label` may send, pay, publish or
/// delete something.
pub fn is_risky_click(role: &str, label: &str) -> bool {
    if !matches!(role, "button" | "link" | "menuitem") {
        return false;
    }
    let folded = fold(label);
    let words: Vec<&str> = folded
        .split(|character: char| !character.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect();
    if words.iter().any(|word| RISKY_WORDS.contains(word)) {
        return true;
    }
    let joined = words.join(" ");
    RISKY_PHRASES
        .iter()
        .any(|phrase| format!(" {joined} ").contains(&format!(" {phrase} ")))
}

/// What only deletes: it asks even where sending and paying do not.
const DELETING_WORDS: &[&str] = &["apagar", "excluir", "deletar", "remover", "delete", "remove"];

pub fn is_deletion(label: &str) -> bool {
    fold(label)
        .split(|character: char| !character.is_alphanumeric())
        .any(|word| DELETING_WORDS.contains(&word))
}

/// Lowercase without the Portuguese accents.
fn fold(text: &str) -> String {
    text.to_lowercase()
        .chars()
        .map(|character| match character {
            'á' | 'à' | 'â' | 'ã' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ó' | 'ò' | 'ô' | 'õ' | 'ö' => 'o',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            other => other,
        })
        .collect()
}

/// A click waiting for the person, as the native card reads it.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ClickRequestView {
    pub request_id: String,
    pub kind: &'static str,
    pub workspace_id: String,
    pub session_id: String,
    pub provider_id: String,
    /// The page it is on.
    pub url: String,
    /// What the button or link says.
    pub label: String,
    pub expires_at_ms: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClickDecision {
    Allowed,
    Denied,
    /// Nobody answered in time.
    TimedOut,
    /// Nobody can answer: the native app is not listening.
    Unavailable,
}

struct Pending {
    view: ClickRequestView,
    answer: oneshot::Sender<bool>,
}

#[derive(Clone, Default)]
pub struct BrowserClickApprovals {
    pending: Arc<Mutex<HashMap<String, Pending>>>,
    /// (session, page, label) allowed, and when.
    allowed: Arc<Mutex<Vec<(String, String, String, Instant)>>>,
}

/// The app's one queue.
pub fn browser_click_approvals() -> &'static BrowserClickApprovals {
    static APPROVALS: OnceLock<BrowserClickApprovals> = OnceLock::new();
    APPROVALS.get_or_init(BrowserClickApprovals::default)
}

/// Removes the card when the agent's call goes away.
struct PendingGuard<'a> {
    approvals: &'a BrowserClickApprovals,
    request_id: String,
}

impl Drop for PendingGuard<'_> {
    fn drop(&mut self) {
        if let Ok(mut pending) = self.approvals.pending.lock() {
            pending.remove(&self.request_id);
        }
    }
}

impl BrowserClickApprovals {
    /// Puts the click before the person and waits for the answer.
    /// `listening`: whether anyone can answer (the native app's stream).
    pub async fn ask(
        &self,
        workspace_id: &str,
        session_id: &str,
        provider_id: &str,
        url: &str,
        label: &str,
        listening: bool,
    ) -> ClickDecision {
        let label: String = label.chars().take(MAX_LABEL_CHARS).collect();
        if self.recently_allowed(session_id, url, &label) {
            return ClickDecision::Allowed;
        }
        if !listening {
            return ClickDecision::Unavailable;
        }
        let request_id = format!("bc-{}", Uuid::new_v4().simple());
        let (answer, decided) = oneshot::channel();
        {
            let Ok(mut pending) = self.pending.lock() else {
                return ClickDecision::Unavailable;
            };
            if pending.len() >= MAX_PENDING {
                return ClickDecision::Unavailable;
            }
            pending.insert(
                request_id.clone(),
                Pending {
                    view: ClickRequestView {
                        request_id: request_id.clone(),
                        kind: "click",
                        workspace_id: workspace_id.to_string(),
                        session_id: session_id.to_string(),
                        provider_id: provider_id.to_string(),
                        url: url.to_string(),
                        label: label.clone(),
                        expires_at_ms: now_ms()
                            .saturating_add(CLICK_APPROVAL_TTL.as_millis() as u64),
                    },
                    answer,
                },
            );
        }
        let _guard = PendingGuard {
            approvals: self,
            request_id,
        };
        match timeout(CLICK_APPROVAL_TTL, decided).await {
            Ok(Ok(true)) => {
                if let Ok(mut allowed) = self.allowed.lock() {
                    allowed.retain(|(.., at)| at.elapsed() < ALLOWED_FOR);
                    allowed.push((
                        session_id.to_string(),
                        url.to_string(),
                        label,
                        Instant::now(),
                    ));
                }
                ClickDecision::Allowed
            }
            Ok(Ok(false)) => ClickDecision::Denied,
            Ok(Err(_)) => ClickDecision::Denied,
            Err(_) => ClickDecision::TimedOut,
        }
    }

    fn recently_allowed(&self, session_id: &str, url: &str, label: &str) -> bool {
        self.allowed.lock().is_ok_and(|allowed| {
            allowed.iter().any(|(session, page, allowed_label, at)| {
                session == session_id
                    && page == url
                    && allowed_label == label
                    && at.elapsed() < ALLOWED_FOR
            })
        })
    }

    /// The allowed click ran: the next one asks again.
    pub fn spent(&self, session_id: &str, url: &str, label: &str) {
        let label: String = label.chars().take(MAX_LABEL_CHARS).collect();
        if let Ok(mut allowed) = self.allowed.lock() {
            allowed.retain(|(session, page, allowed_label, _)| {
                !(session == session_id && page == url && *allowed_label == label)
            });
        }
    }

    /// The clicks waiting, soonest to expire first.
    pub fn pending(&self) -> Vec<ClickRequestView> {
        let mut views: Vec<ClickRequestView> = self
            .pending
            .lock()
            .map(|pending| {
                pending
                    .values()
                    .map(|request| request.view.clone())
                    .collect()
            })
            .unwrap_or_default();
        views.sort_by(|left, right| {
            (left.expires_at_ms, &left.request_id).cmp(&(right.expires_at_ms, &right.request_id))
        });
        views
    }

    /// The person's answer; the first one wins.
    pub fn answer(
        &self,
        request_id: &str,
        workspace_id: &str,
        session_id: &str,
        allow: bool,
    ) -> Result<(), String> {
        let request = {
            let mut pending = self
                .pending
                .lock()
                .map_err(|_| "browser click approvals are unavailable".to_string())?;
            let matches = pending.get(request_id).is_some_and(|request| {
                request.view.workspace_id == workspace_id && request.view.session_id == session_id
            });
            matches.then(|| pending.remove(request_id)).flatten()
        };
        let request = request.ok_or_else(|| "browser click request is unavailable".to_string())?;
        let _ = request.answer.send(allow);
        Ok(())
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as u64)
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_consequential_buttons_and_links_are_risky() {
        for (role, label) in [
            ("button", "Finalizar compra"),
            ("button", "Pagar R$ 49,90"),
            ("button", "Excluir conta"),
            ("link", "Publicar agora"),
            ("button", "Place order"),
            ("button", "Send"),
            ("menuitem", "Delete repository"),
            ("button", "ENVIAR"),
        ] {
            assert!(is_risky_click(role, label), "{label}");
        }
        for (role, label) in [
            ("button", "Pesquisar"),
            ("button", "Search"),
            ("link", "Tamandua - Wikipedia"),
            ("button", "Próxima página"),
            ("textbox", "Enviar"),
            ("button", "Postagens recentes"),
            ("link", "Sending tips"),
        ] {
            assert!(!is_risky_click(role, label), "{label}");
        }
    }

    #[test]
    fn deleting_is_told_from_sending_and_paying() {
        assert!(is_deletion("Excluir produto") && is_deletion("Delete account"));
        assert!(!is_deletion("Pagar agora") && !is_deletion("Enviar") && !is_deletion("Finalizar pedido"));
    }

    #[tokio::test]
    async fn a_risky_click_waits_for_the_person_and_an_allow_covers_its_retry() {
        let approvals = BrowserClickApprovals::default();
        // Nobody listening: the agent hears it at once.
        assert_eq!(
            approvals
                .ask("w", "s", "codex", "https://loja.test/", "Pagar", false)
                .await,
            ClickDecision::Unavailable
        );
        let asking = {
            let approvals = approvals.clone();
            tokio::spawn(async move {
                approvals
                    .ask("w", "s", "codex", "https://loja.test/", "Pagar", true)
                    .await
            })
        };
        let request = loop {
            if let Some(request) = approvals.pending().pop() {
                break request;
            }
            tokio::task::yield_now().await;
        };
        assert_eq!((request.kind, request.label.as_str()), ("click", "Pagar"));
        // Another task cannot answer it.
        assert!(approvals
            .answer(&request.request_id, "w", "other", true)
            .is_err());
        approvals
            .answer(&request.request_id, "w", "s", true)
            .unwrap();
        assert_eq!(asking.await.unwrap(), ClickDecision::Allowed);
        assert!(approvals.pending().is_empty());
        // The retry on the same page passes without a card, even unheard.
        assert_eq!(
            approvals
                .ask("w", "s", "codex", "https://loja.test/", "Pagar", false)
                .await,
            ClickDecision::Allowed
        );
        // Once the click ran, the same button asks again.
        approvals.spent("s", "https://loja.test/", "Pagar");
        assert_eq!(
            approvals
                .ask("w", "s", "codex", "https://loja.test/", "Pagar", false)
                .await,
            ClickDecision::Unavailable
        );
        // A different button asks again; "Negar" says no.
        let asking = {
            let approvals = approvals.clone();
            tokio::spawn(async move {
                approvals
                    .ask("w", "s", "codex", "https://loja.test/", "Excluir", true)
                    .await
            })
        };
        let request = loop {
            if let Some(request) = approvals.pending().pop() {
                break request;
            }
            tokio::task::yield_now().await;
        };
        approvals
            .answer(&request.request_id, "w", "s", false)
            .unwrap();
        assert_eq!(asking.await.unwrap(), ClickDecision::Denied);
    }
}
