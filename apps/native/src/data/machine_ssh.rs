//! A machine's SSH route (`/api/v1/machines/:id/ssh`) and a task's port
//! through it (`…/ports/forward`): `localhost:<port>` here is the task's
//! server there.

use serde_json::{Value, json};

use super::desktop_api::{ApiError, DesktopApi, encode};

fn address(value: Value) -> Option<String> {
    value
        .get("address")
        .and_then(Value::as_str)
        .map(str::to_string)
}

impl DesktopApi {
    pub fn machine_ssh(&self, id: &str) -> Result<Option<String>, ApiError> {
        Ok(address(
            self.get(&format!("/api/v1/machines/{}/ssh", encode(id)))?,
        ))
    }

    /// Checks DCC's key gets in at `address` ("usuário@endereço"), then
    /// keeps it.
    pub fn set_machine_ssh(
        &self,
        id: &str,
        address_text: &str,
    ) -> Result<Option<String>, ApiError> {
        self.request_waiting(
            "PUT",
            &format!("/api/v1/machines/{}/ssh", encode(id)),
            Some(&json!({ "address": address_text })),
            std::time::Duration::from_secs(40),
        )
        .map(address)
    }

    pub fn forget_machine_ssh(&self, id: &str) -> Result<(), ApiError> {
        self.request_waiting(
            "DELETE",
            &format!("/api/v1/machines/{}/ssh", encode(id)),
            None,
            std::time::Duration::from_secs(5),
        )
        .map(|_| ())
    }

    /// The task's `port` on the machine, opened here: the port to use on
    /// this computer.
    pub fn forward_machine_port(&self, id: &str, port: u16) -> Result<u16, ApiError> {
        let value = self.request_waiting(
            "POST",
            &format!("/api/v1/machines/{}/ports/forward", encode(id)),
            Some(&json!({ "port": port })),
            std::time::Duration::from_secs(40),
        )?;
        value
            .get("localPort")
            .and_then(Value::as_u64)
            .and_then(|port| u16::try_from(port).ok())
            .ok_or_else(|| ApiError::Failed("a porta não abriu".into()))
    }
}

/// `http://localhost:41020/x` → 41020: a task's own port.
pub fn local_port(url: &str) -> Option<u16> {
    let rest = url
        .strip_prefix("http://")
        .or_else(|| url.strip_prefix("https://"))?;
    let authority = rest.split(['/', '?', '#']).next()?;
    let (host, port) = authority.rsplit_once(':')?;
    matches!(host, "localhost" | "127.0.0.1")
        .then(|| port.parse().ok())
        .flatten()
}

/// The same address on this computer's port.
pub fn on_port(url: &str, from: u16, to: u16) -> String {
    url.replacen(&format!(":{from}"), &format!(":{to}"), 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tasks_port_is_read_from_its_address_and_moved() {
        assert_eq!(local_port("http://localhost:41020"), Some(41020));
        assert_eq!(local_port("http://127.0.0.1:3000/app?x=1"), Some(3000));
        assert_eq!(local_port("https://example.com:443/"), None);
        assert_eq!(local_port("http://localhost/"), None);
        assert_eq!(
            on_port("http://localhost:3000/app", 3000, 51000),
            "http://localhost:51000/app"
        );
    }
}
