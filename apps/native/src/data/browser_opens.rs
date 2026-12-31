//! The agents' requests to open a page in the Browser
//! (`/api/v1/browser/bridge/opens/*`). While this app listens on the stream
//! it answers them instead of the desktop: the stream brings the requests
//! waiting for the person (again whenever they change) and the ones a
//! phone allowed; "Abrir e permitir" and "Negar" answer one (first answer
//! wins), and the open is confirmed with the Browser's lifecycle token.
//! Blocking: call it off the UI thread.

use std::time::Duration;

use serde::Deserialize;
use serde_json::json;

use crate::data::desktop_api::{ApiError, DesktopApi, encode};
use crate::data::sse::{Body, SseFrames};

/// `BrowserOpenRequest`
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct OpenRequest {
    pub request_id: String,
    pub workspace_id: String,
    pub session_id: String,
    pub provider_id: String,
    pub url: String,
    pub reason: String,
    pub expires_at_ms: u64,
    /// The task needs no prompt; it opens at once while it is on screen.
    pub preapproved: bool,
    /// The project whose test profile the page opens with; empty: the
    /// person's own logins.
    pub test_profile: String,
    /// `"click"`: a consequential click on the task's page waiting for the
    /// person (`label` is what the button says, `url` its page);
    /// `"simulator"`: a paired `machine` that wants this Mac's `simulator`;
    /// an open otherwise.
    pub kind: String,
    pub label: String,
    pub simulator: String,
    /// The paired machine whose task asked, by name and id: its own
    /// browser opens the page there. Empty for this Mac's tasks.
    pub machine: String,
    pub machine_id: String,
    /// That task's page opens in this Mac's Browser, with the person's own
    /// logins, once they allow the task.
    pub here: bool,
}

impl OpenRequest {
    /// Asked by a paired machine's task: the machine opens it.
    pub fn on_machine(&self) -> bool {
        !self.machine_id.is_empty() && !self.here
    }

    /// A page of a test, in its project's test profile.
    pub fn is_test(&self) -> bool {
        !self.test_profile.is_empty()
    }

    /// A consequential click, not an open.
    pub fn is_click(&self) -> bool {
        self.kind == "click"
    }

    /// A machine's agent that wants this Mac's iOS Simulator.
    pub fn is_simulator(&self) -> bool {
        self.kind == "simulator"
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OpensEvent {
    /// The requests waiting, soonest to expire first.
    Waiting(Vec<OpenRequest>),
    /// Allowed elsewhere (a phone, the desktop's panel): open it.
    Approved(OpenRequest),
    /// A machine's browser opened this page for its task's agent.
    MachineOpened(OpenRequest),
}

/// The stream's events, one at a time; `None` once it ends.
pub struct OpensStream {
    body: Body,
    frames: SseFrames,
}

impl OpensStream {
    /// Parses one frame (`open-requests`, `open-approved`, `machine-opened`;
    /// others skipped).
    pub fn event(name: &str, data: &str) -> Option<OpensEvent> {
        match name {
            "open-requests" => serde_json::from_str(data).ok().map(OpensEvent::Waiting),
            "open-approved" => serde_json::from_str(data).ok().map(OpensEvent::Approved),
            "machine-opened" => serde_json::from_str(data)
                .ok()
                .map(OpensEvent::MachineOpened),
            _ => None,
        }
    }
}

impl Iterator for OpensStream {
    type Item = OpensEvent;

    fn next(&mut self) -> Option<OpensEvent> {
        use std::io::Read;
        let mut buffer = [0u8; 16 * 1024];
        loop {
            while let Some((name, data)) = self.frames.next_frame() {
                if let Some(event) = Self::event(&name, &data) {
                    return Some(event);
                }
            }
            match self.body.read(&mut buffer) {
                Ok(0) | Err(_) => return None,
                Ok(read) => self.frames.feed(&buffer[..read]),
            }
        }
    }
}

impl DesktopApi {
    /// Brings `url`'s port of the machine the task runs on to this Mac.
    pub fn browser_machine_port(&self, workspace_id: &str, url: &str) -> Result<(), ApiError> {
        self.post(
            "/api/v1/browser/bridge/machine-port",
            &json!({ "workspaceId": workspace_id, "url": url }),
        )
        .map(|_| ())
    }

    pub fn browser_opens(&self) -> Result<OpensStream, ApiError> {
        let (reader, chunked) = self.open_stream(
            "/api/v1/browser/bridge/opens/stream",
            Duration::from_secs(45),
        )?;
        Ok(OpensStream {
            body: Body::new(reader, chunked),
            frames: SseFrames::default(),
        })
    }

    fn answer_open(
        &self,
        request: &OpenRequest,
        action: &str,
        token: Option<u64>,
    ) -> Result<serde_json::Value, ApiError> {
        self.post(
            &format!(
                "/api/v1/browser/bridge/opens/{}/{action}",
                encode(&request.request_id)
            ),
            &json!({
                "workspaceId": request.workspace_id,
                "sessionId": request.session_id,
                "lifecycleToken": token,
            }),
        )
    }

    /// "Abrir e permitir": the request is this app's to open now.
    pub fn browser_open_allow(&self, request: &OpenRequest) -> Result<(), ApiError> {
        self.answer_open(request, "allow", None).map(|_| ())
    }

    pub fn browser_open_deny(&self, request: &OpenRequest) -> Result<(), ApiError> {
        self.answer_open(request, "deny", None).map(|_| ())
    }

    /// "Permitir clique" or "Negar" on a consequential click.
    pub fn browser_click_answer(&self, request: &OpenRequest, allow: bool) -> Result<(), ApiError> {
        self.post(
            &format!(
                "/api/v1/browser/bridge/clicks/{}/{}",
                encode(&request.request_id),
                if allow { "allow" } else { "deny" }
            ),
            &json!({
                "workspaceId": request.workspace_id,
                "sessionId": request.session_id,
            }),
        )
        .map(|_| ())
    }

    /// The answer to a machine's request (this Mac's server takes it
    /// there), or to one for this Mac's simulator or Browser.
    pub fn machine_request_answer(
        &self,
        request: &OpenRequest,
        allow: bool,
    ) -> Result<(), ApiError> {
        self.post(
            &format!(
                "/api/v1/mobile/agent-requests/{}/respond",
                encode(&request.request_id)
            ),
            &json!({ "allow": allow }),
        )
        .map(|_| ())
    }

    /// The Browser opened it on this lifecycle: the approval is complete.
    pub fn browser_open_ack(&self, request: &OpenRequest, token: u64) -> Result<(), ApiError> {
        self.answer_open(request, "opened", Some(token)).map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_streams_events_read_like_the_desktop_sends_them() {
        let waiting = OpensStream::event(
            "open-requests",
            r#"[{"requestId":"r-1","workspaceId":"w-1","sessionId":"s-1","providerId":"claude","url":"https://ex.com/","reason":"ver","expiresAtMs":9,"preapproved":true}]"#,
        );
        let Some(OpensEvent::Waiting(requests)) = waiting else {
            panic!("the list");
        };
        assert_eq!(requests[0].url, "https://ex.com/");
        assert!(requests[0].preapproved);
        assert!(matches!(
            OpensStream::event("open-approved", r#"{"requestId":"r-2"}"#),
            Some(OpensEvent::Approved(request)) if request.request_id == "r-2"
        ));
        assert_eq!(OpensStream::event("keep-alive", ""), None);
        // A consequential click rides the same list.
        let Some(OpensEvent::Waiting(requests)) = OpensStream::event(
            "open-requests",
            r#"[{"requestId":"bc-1","kind":"click","workspaceId":"w-1","sessionId":"s-1","providerId":"codex","url":"https://loja.test/","label":"Pagar","expiresAtMs":9}]"#,
        ) else {
            panic!("the list");
        };
        assert!(requests[0].is_click());
        assert_eq!(requests[0].label, "Pagar");
    }
}
