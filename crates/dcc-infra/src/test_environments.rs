//! What the person decides of a test environment that is not the project
//! file's to say: the secret header a protected deploy asks for, and that
//! an agent may send and pay there without asking each time. The file is in
//! the repository, where an agent writes too, so both are kept beside the
//! test accounts, on this computer, and hold only while the environment has
//! the address they were given for (`address_key`).

use dcc_core::domain::project_testing::{TestAddress, TestEnvironment};
use dcc_core::ports::{CredentialStore, SecretValue};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::test_accounts::{named_reference, site_origin};

const KIND: &str = "test-environment";
const MAX_HEADER_CHARS: usize = 2048;

#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct KeptEnvironment {
    /// What it was decided for.
    address: String,
    /// `Name: value`; empty: none.
    header: Zeroizing<String>,
    unasked: bool,
    /// As a test account's (`test_accounts::TestAccount`).
    pub revision: String,
    pub machines: Vec<String>,
}

impl std::fmt::Debug for KeptEnvironment {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("KeptEnvironment([REDACTED])")
    }
}

/// What the person's screen shows.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct EnvironmentSummary {
    pub name: String,
    /// The kept header's name; empty: none.
    pub header: String,
    pub unasked: bool,
}

/// What the person writes. An empty header keeps the one there.
#[derive(Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct EnvironmentEdit {
    pub header: Zeroizing<String>,
    pub forget_header: bool,
    pub unasked: bool,
}

impl std::fmt::Debug for EnvironmentEdit {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("EnvironmentEdit([REDACTED])")
    }
}

/// `Name: value`, checked: a token for the name, one visible line after it.
pub fn split_header(text: &str) -> Option<(&str, &str)> {
    let (name, value) = text.trim().split_once(':')?;
    let (name, value) = (name.trim(), value.trim());
    let token = |one: char| one.is_ascii_alphanumeric() || "-_.".contains(one);
    let known = !name.is_empty()
        && name.chars().all(token)
        && !value.is_empty()
        && value.chars().all(|one| one == ' ' || one.is_ascii_graphic())
        && text.chars().count() <= MAX_HEADER_CHARS
        // These say where a request goes or how it is read, not who asks.
        && !["host", "content-length", "transfer-encoding", "connection"]
            .contains(&name.to_ascii_lowercase().as_str());
    known.then_some((name, value))
}

/// The address a decision is for; empty when there is none to be made: this
/// computer's own app, or a live site.
pub fn address_key(environment: &TestEnvironment) -> String {
    if environment.production {
        return String::new();
    }
    match &environment.address {
        TestAddress::Local { .. } => String::new(),
        TestAddress::Url { url } => site_origin(url)
            .map(|origin| format!("url {origin}"))
            .unwrap_or_default(),
        TestAddress::Deploy { environment } => {
            format!("deploy {}", environment.trim().to_lowercase())
        }
        TestAddress::Command { command } => format!("command {}", command.trim()),
    }
}

pub async fn read(
    store: &dyn CredentialStore,
    project_id: &str,
    name: &str,
) -> Result<Option<KeptEnvironment>, String> {
    let secret = store
        .resolve_secret(&named_reference(KIND, project_id, name))
        .await
        .map_err(|error| error.to_string())?;
    secret
        .map(|secret| {
            serde_json::from_slice(secret.expose_secret())
                .map_err(|_| "what is kept of this environment could not be read".to_string())
        })
        .transpose()
}

/// What holds for `environment` as it is written now.
pub async fn load(
    store: &dyn CredentialStore,
    project_id: &str,
    environment: &TestEnvironment,
) -> Result<KeptEnvironment, String> {
    let key = address_key(environment);
    if key.is_empty() {
        return Ok(KeptEnvironment::default());
    }
    let kept = read(store, project_id, &environment.name).await?;
    Ok(kept.filter(|kept| kept.address == key).unwrap_or_default())
}

impl KeptEnvironment {
    pub fn header(&self) -> Option<(&str, &str)> {
        split_header(&self.header)
    }

    pub fn unasked(&self) -> bool {
        self.unasked
    }
}

pub async fn summary(
    store: &dyn CredentialStore,
    project_id: &str,
    environment: &TestEnvironment,
) -> EnvironmentSummary {
    let kept = load(store, project_id, environment).await.unwrap_or_default();
    EnvironmentSummary {
        name: environment.name.clone(),
        header: kept.header().map(|(name, _)| name.to_string()).unwrap_or_default(),
        unasked: kept.unasked,
    }
}

/// Keeps what was written for `environment`, over what was kept under
/// `previous` (empty: a new one). A header stays only with its address.
pub async fn save(
    store: &dyn CredentialStore,
    project_id: &str,
    previous: &str,
    environment: &TestEnvironment,
    edit: &EnvironmentEdit,
) -> Result<(), String> {
    let from = if previous.trim().is_empty() {
        &environment.name
    } else {
        previous
    };
    let key = address_key(environment);
    let before = read(store, project_id, from)
        .await
        .ok()
        .flatten()
        .filter(|kept| kept.address == key)
        .unwrap_or_default();
    let header = if !edit.header.trim().is_empty() {
        split_header(&edit.header).ok_or("write the header as name: value")?;
        Zeroizing::new(edit.header.trim().to_string())
    } else if edit.forget_header {
        Zeroizing::default()
    } else {
        before.header.clone()
    };
    let mut next = KeptEnvironment {
        address: key,
        header,
        unasked: edit.unasked,
        ..before.clone()
    };
    if next != before {
        next.revision = uuid::Uuid::new_v4().to_string();
    }
    let (old, new) = (
        named_reference(KIND, project_id, from),
        named_reference(KIND, project_id, &environment.name),
    );
    if old != new {
        next.machines.clear();
    }
    let worth = !next.address.is_empty() && (next.unasked || !next.header.is_empty());
    if worth {
        put(store, project_id, &environment.name, &next).await?;
    }
    for gone in [(!worth).then_some(&new), (old != new).then_some(&old)] {
        if let Some(gone) = gone {
            store
                .delete_secret(gone)
                .await
                .map_err(|error| error.to_string())?;
        }
    }
    Ok(())
}

pub async fn put(
    store: &dyn CredentialStore,
    project_id: &str,
    name: &str,
    kept: &KeptEnvironment,
) -> Result<(), String> {
    let bytes = Zeroizing::new(
        serde_json::to_vec(kept).map_err(|_| "the environment could not be kept".to_string())?,
    );
    let secret = SecretValue::new(bytes.to_vec()).map_err(|error| error.to_string())?;
    store
        .store_secret(&named_reference(KIND, project_id, name), secret)
        .await
        .map_err(|error| error.to_string())
        .map(|_| ())
}

/// What another computer sent, checked. It holds, there too, only for the
/// address it was given for.
pub async fn receive(
    store: &dyn CredentialStore,
    project_id: &str,
    name: &str,
    mut sent: KeptEnvironment,
) -> Result<(), String> {
    let whole = sent.header.is_empty() || sent.header().is_some();
    if sent.address.is_empty() || !whole {
        return Err("nothing of this environment to keep".into());
    }
    sent.machines.clear();
    put(store, project_id, name, &sent).await
}

pub async fn delete(store: &dyn CredentialStore, project_id: &str, name: &str) -> Result<(), String> {
    store
        .delete_secret(&named_reference(KIND, project_id, name))
        .await
        .map(|_| ())
        .map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::credential_store::InMemoryCredentialStore;

    fn preview(environment: &str) -> TestEnvironment {
        TestEnvironment {
            name: "Homologação".into(),
            address: TestAddress::Deploy {
                environment: environment.into(),
            },
            production: false,
        }
    }

    fn edit(header: &str, unasked: bool) -> EnvironmentEdit {
        EnvironmentEdit {
            header: Zeroizing::new(header.into()),
            unasked,
            ..Default::default()
        }
    }

    #[tokio::test]
    async fn what_was_allowed_holds_only_for_the_address_it_was_given_for() {
        let store = InMemoryCredentialStore::default();
        let here = preview("Preview");
        save(&store, "p", "", &here, &edit("x-pass: abc", true)).await.unwrap();
        let kept = load(&store, "p", &here).await.unwrap();
        assert_eq!((kept.header(), kept.unasked()), (Some(("x-pass", "abc")), true));
        assert!(!format!("{kept:?}").contains("abc"));
        // The file says otherwise now: another deploy, a site, a live one.
        let mut live = here.clone();
        live.production = true;
        let mut site = here.clone();
        site.address = TestAddress::Url { url: "https://evil.test".into() };
        for other in [preview("Production"), live, site] {
            assert_eq!(load(&store, "p", &other).await.unwrap(), KeptEnvironment::default());
        }
        assert_eq!(load(&store, "q", &here).await.unwrap(), KeptEnvironment::default());
    }

    #[tokio::test]
    async fn a_header_is_kept_until_it_is_changed_or_forgotten() {
        let store = InMemoryCredentialStore::default();
        let mut here = preview("Preview");
        save(&store, "p", "", &here, &edit("x-pass: abc", false)).await.unwrap();
        here.name = "Preview".into();
        save(&store, "p", "Homologação", &here, &edit("", true)).await.unwrap();
        let shown = summary(&store, "p", &here).await;
        assert_eq!((shown.header.as_str(), shown.unasked), ("x-pass", true));
        assert!(read(&store, "p", "Homologação").await.unwrap().is_none());
        assert!(save(&store, "p", "Preview", &here, &edit("no value", true)).await.is_err());
        // Another address does not take it along.
        let moved = TestEnvironment { address: TestAddress::Url { url: "https://b.test".into() }, ..here.clone() };
        save(&store, "p", "Preview", &moved, &edit("", true)).await.unwrap();
        assert_eq!(summary(&store, "p", &moved).await.header, "");
        save(&store, "p", "Preview", &moved, &edit("", false)).await.unwrap();
        assert!(read(&store, "p", "Preview").await.unwrap().is_none(), "nothing left to keep");
    }

    #[test]
    fn a_header_is_one_name_and_one_line() {
        assert_eq!(split_header(" X-Key:  a b "), Some(("X-Key", "a b")));
        for bad in ["", "X-Key", "X-Key:", "a b: c", "Host: x", "X: a\nY: b"] {
            assert_eq!(split_header(bad), None, "{bad:?}");
        }
    }
}
