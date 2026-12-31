//! A project's test accounts, kept in the system's store (`credential_store`)
//! whole: login, password, the authenticator's key and where they may be
//! typed. `testing.md` has only their names. Nothing here is ever given to an
//! agent, a phone, the database or a log: what leaves is `AccountSummary`.

use dcc_core::domain::browser::validate_browser_url;
use dcc_core::domain::mcp::McpSecretReferenceId;
use dcc_core::ports::{CredentialStore, SecretValue};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use crate::totp::TotpKey;

pub const TEST_ACCOUNT_SERVICE: &str = "com.devcommandcenter.app.test-accounts";
const MAX_FIELD_CHARS: usize = 512;
const MAX_SITES: usize = 12;

#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TestAccount {
    pub login: String,
    pub password: Zeroizing<String>,
    /// The authenticator's key as the person pasted it; empty: none.
    pub totp: Zeroizing<String>,
    /// The exact origins the password may be typed in.
    pub sites: Vec<String>,
    /// Another one at each change, so a copy on a machine is known to be of
    /// before it without looking at a secret. Empty: never changed since.
    pub revision: String,
    /// The machines it was sent to, by id. Said only on this computer.
    pub machines: Vec<String>,
}

impl std::fmt::Debug for TestAccount {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("TestAccount([REDACTED])")
    }
}

/// What the person's screen shows of one.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AccountSummary {
    pub name: String,
    /// The computer has its password.
    pub kept: bool,
    pub login: String,
    pub has_totp: bool,
    pub sites: Vec<String>,
}

/// What the person writes. An empty password, or no key, keeps the one there.
#[derive(Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AccountEdit {
    pub login: String,
    pub password: Zeroizing<String>,
    pub totp: Zeroizing<String>,
    /// The key goes away.
    pub forget_totp: bool,
    pub sites: Vec<String>,
}

impl std::fmt::Debug for AccountEdit {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("AccountEdit([REDACTED])")
    }
}

/// `localhost:3000` or `https://loja.test/entrar` as the exact origin.
pub fn site_origin(text: &str) -> Result<String, String> {
    let text = text.trim();
    let full = if text.contains("://") {
        text.to_string()
    } else {
        let host = text.split(['/', ':']).next().unwrap_or_default();
        let local = host == "localhost" || host.ends_with(".localhost") || host == "127.0.0.1";
        format!("{}://{text}", if local { "http" } else { "https" })
    };
    if full.contains('*') {
        return Err("each address is one exact site".into());
    }
    let url = validate_browser_url(&full).map_err(|_| format!("“{text}” is not a site's address"))?;
    Ok(url.origin().ascii_serialization())
}

pub fn is_local_site(origin: &str) -> bool {
    url::Url::parse(origin).is_ok_and(|url| match url.host() {
        Some(url::Host::Domain(host)) => host == "localhost" || host.ends_with(".localhost"),
        Some(url::Host::Ipv4(host)) => host.is_loopback(),
        Some(url::Host::Ipv6(host)) => host.is_loopback(),
        None => false,
    })
}

impl TestAccount {
    /// Whether it may be typed at `origin`: one of its own sites or, when
    /// one of them is on this computer, the app DCC itself runs for the test
    /// (`running`), which takes another free port each time.
    pub fn enters(&self, origin: &str, running: Option<&str>) -> bool {
        if self.sites.iter().any(|site| site == origin) {
            return true;
        }
        let port = |site: &str| {
            url::Url::parse(site)
                .ok()
                .and_then(|url| url.port_or_known_default())
        };
        running.is_some_and(|running| {
            is_local_site(origin)
                && is_local_site(running)
                && port(origin) == port(running)
                && self.sites.iter().any(|site| is_local_site(site))
        })
    }

    /// The account after `edit`, checked.
    fn edited(&self, edit: &AccountEdit) -> Result<Self, String> {
        let mut next = self.clone();
        next.login = edit.login.trim().to_string();
        if !edit.password.is_empty() {
            next.password = edit.password.clone();
        }
        if edit.forget_totp {
            next.totp = Default::default();
        } else if !edit.totp.trim().is_empty() {
            next.totp = Zeroizing::new(edit.totp.trim().to_string());
        }
        if next.login.is_empty() {
            return Err("the login is needed".into());
        }
        if next.password.is_empty() {
            return Err("the password is needed".into());
        }
        if [&next.login, &*next.password, &*next.totp].iter().any(|field| {
            field.chars().count() > MAX_FIELD_CHARS || field.chars().any(char::is_control)
        }) {
            return Err("a field is too long or has a line break".into());
        }
        if !next.totp.is_empty() {
            TotpKey::parse(&next.totp)?;
        }
        next.sites.clear();
        for site in edit.sites.iter().filter(|site| !site.trim().is_empty()) {
            let origin = site_origin(site)?;
            if !next.sites.contains(&origin) {
                next.sites.push(origin);
            }
        }
        if next.sites.len() > MAX_SITES {
            return Err("too many addresses".into());
        }
        if next != *self {
            next.revision = uuid::Uuid::new_v4().to_string();
        }
        Ok(next)
    }
}

/// One store entry per account; names are the person's, so they go hashed.
fn reference(project_id: &str, name: &str) -> McpSecretReferenceId {
    named_reference("test-account", project_id, name)
}

pub(crate) fn named_reference(kind: &str, project_id: &str, name: &str) -> McpSecretReferenceId {
    let name = name.trim().to_lowercase();
    let hash: String = Sha256::digest(name.as_bytes())
        .iter()
        .take(16)
        .map(|byte| format!("{byte:02x}"))
        .collect();
    McpSecretReferenceId(format!("{kind}:{project_id}:{hash}"))
}

pub async fn load(
    store: &dyn CredentialStore,
    project_id: &str,
    name: &str,
) -> Result<Option<TestAccount>, String> {
    let secret = store
        .resolve_secret(&reference(project_id, name))
        .await
        .map_err(|error| error.to_string())?;
    secret
        .map(|secret| {
            // Never serde's own words: they may quote the value.
            serde_json::from_slice(secret.expose_secret())
                .map_err(|_| "the kept account could not be read".to_string())
        })
        .transpose()
}

pub async fn summary(store: &dyn CredentialStore, project_id: &str, name: &str) -> AccountSummary {
    let account = load(store, project_id, name).await.ok().flatten();
    let kept = account.is_some();
    let account = account.unwrap_or_default();
    AccountSummary {
        name: name.to_string(),
        kept,
        login: account.login.clone(),
        has_totp: !account.totp.is_empty(),
        sites: account.sites.clone(),
    }
}

/// Keeps what was written over the account called `previous` (empty: a new
/// one). The old name's entry goes only once the new one is in.
pub async fn save(
    store: &dyn CredentialStore,
    project_id: &str,
    previous: &str,
    name: &str,
    edit: &AccountEdit,
) -> Result<(), String> {
    let from = if previous.trim().is_empty() { name } else { previous };
    let before = load(store, project_id, from).await?.unwrap_or_default();
    let mut next = before.edited(edit)?;
    let (old, new) = (reference(project_id, from), reference(project_id, name));
    if old != new {
        // A machine knows it by the old name.
        next.machines.clear();
    }
    put(store, project_id, name, &next).await?;
    if old != new {
        store
            .delete_secret(&old)
            .await
            .map_err(|error| error.to_string())?;
    }
    Ok(())
}

/// Keeps `account` whole under `name`: what `save` checked, or what the
/// person's other computer sent.
pub async fn put(
    store: &dyn CredentialStore,
    project_id: &str,
    name: &str,
    account: &TestAccount,
) -> Result<(), String> {
    let bytes = Zeroizing::new(
        serde_json::to_vec(account).map_err(|_| "the account could not be kept".to_string())?,
    );
    let secret = SecretValue::new(bytes.to_vec()).map_err(|error| error.to_string())?;
    store
        .store_secret(&reference(project_id, name), secret)
        .await
        .map_err(|error| error.to_string())
        .map(|_| ())
}

/// An account another computer sent, checked as one written here.
pub async fn receive(
    store: &dyn CredentialStore,
    project_id: &str,
    name: &str,
    sent: TestAccount,
) -> Result<(), String> {
    let edit = AccountEdit {
        login: sent.login,
        password: sent.password,
        totp: sent.totp,
        forget_totp: false,
        sites: sent.sites,
    };
    let mut account = TestAccount::default().edited(&edit)?;
    account.revision = sent.revision;
    put(store, project_id, name, &account).await
}

pub async fn delete(store: &dyn CredentialStore, project_id: &str, name: &str) -> Result<(), String> {
    store
        .delete_secret(&reference(project_id, name))
        .await
        .map(|_| ())
        .map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::credential_store::InMemoryCredentialStore;

    fn edit(password: &str, sites: &[&str]) -> AccountEdit {
        AccountEdit {
            login: " teste@loja.test ".into(),
            password: Zeroizing::new(password.into()),
            sites: sites.iter().map(|site| site.to_string()).collect(),
            ..Default::default()
        }
    }

    #[tokio::test]
    async fn what_is_shown_never_has_the_secrets_and_an_edit_keeps_them() {
        let store = InMemoryCredentialStore::default();
        let mut first = edit("s3nha-de-teste", &["localhost:3000", "http://localhost:3000/entrar"]);
        first.totp = Zeroizing::new("GEZD GNBV".into());
        save(&store, "p-1", "", "Lojista", &first).await.unwrap();
        let shown = summary(&store, "p-1", "lojista ").await;
        assert!(shown.kept && shown.has_totp);
        assert_eq!(shown.login, "teste@loja.test");
        assert_eq!(shown.sites, ["http://localhost:3000"]);
        let wire = serde_json::to_string(&shown).unwrap();
        assert!(!wire.contains("s3nha") && !wire.contains("GEZD"), "{wire}");
        assert!(!format!("{first:?}").contains("s3nha"));
        assert!(!summary(&store, "p-2", "Lojista").await.kept, "another project's");

        // Renamed with the password left blank: the same one, only there.
        save(&store, "p-1", "Lojista", "Vendedor", &edit("", &["localhost:3000"]))
            .await
            .unwrap();
        assert!(!summary(&store, "p-1", "Lojista").await.kept);
        let kept = load(&store, "p-1", "Vendedor").await.unwrap().unwrap();
        assert_eq!((kept.password.as_str(), kept.totp.as_str()), ("s3nha-de-teste", "GEZD GNBV"));
        assert_eq!(format!("{kept:?}"), "TestAccount([REDACTED])");
        let mut forget = edit("", &["localhost:3000"]);
        forget.forget_totp = true;
        save(&store, "p-1", "Vendedor", "Vendedor", &forget).await.unwrap();
        assert!(!summary(&store, "p-1", "Vendedor").await.has_totp);
        delete(&store, "p-1", "Vendedor").await.unwrap();
        assert!(!summary(&store, "p-1", "Vendedor").await.kept);
    }

    #[tokio::test]
    async fn a_copy_elsewhere_is_known_to_be_of_before_a_change() {
        let (here, there) = (InMemoryCredentialStore::default(), InMemoryCredentialStore::default());
        let first = edit("s3nha", &["localhost:3000"]);
        save(&here, "p", "", "A", &first).await.unwrap();
        let mut kept = load(&here, "p", "A").await.unwrap().unwrap();
        kept.machines.push("m-1".into());
        put(&here, "p", "A", &kept).await.unwrap();
        receive(&there, "p", "A", kept.clone()).await.unwrap();
        let copy = load(&there, "p", "A").await.unwrap().unwrap();
        assert_eq!((&copy.revision, &copy.password), (&kept.revision, &kept.password));
        assert!(copy.machines.is_empty());

        // Saved with nothing changed it is the same one; changed, another.
        save(&here, "p", "A", "A", &first).await.unwrap();
        assert_eq!(load(&here, "p", "A").await.unwrap().unwrap(), kept);
        save(&here, "p", "A", "A", &edit("outra", &["localhost:3000"])).await.unwrap();
        let changed = load(&here, "p", "A").await.unwrap().unwrap();
        assert_ne!(changed.revision, copy.revision);
        assert_eq!(changed.machines, ["m-1"]);
        save(&here, "p", "A", "B", &edit("", &["localhost:3000"])).await.unwrap();
        assert!(load(&here, "p", "B").await.unwrap().unwrap().machines.is_empty());

        kept.sites = vec!["https://*.loja.com".into()];
        assert!(receive(&there, "p", "A", kept).await.is_err(), "checked there too");
    }

    #[tokio::test]
    async fn an_account_needs_a_password_and_exact_sites() {
        let store = InMemoryCredentialStore::default();
        for bad in [
            edit("", &["localhost:3000"]),
            edit("x", &["https://*.vercel.app"]),
            edit("x", &["http://loja.com"]),
            edit("x\ny", &["localhost:3000"]),
        ] {
            assert!(save(&store, "p", "", "A", &bad).await.is_err());
        }
        let mut wrong_key = edit("x", &["localhost:3000"]);
        wrong_key.totp = Zeroizing::new("123456".into());
        assert!(save(&store, "p", "", "A", &wrong_key).await.is_err());
        assert!(!summary(&store, "p", "A").await.kept);
    }

    #[test]
    fn the_password_goes_only_to_the_exact_site_or_the_app_dcc_runs() {
        let account = |sites: &[&str]| TestAccount {
            sites: sites.iter().map(|site| site_origin(site).unwrap()).collect(),
            ..Default::default()
        };
        let local = account(&["localhost:3000"]);
        assert!(local.enters("http://localhost:3000", None));
        assert!(!local.enters("http://localhost:4100", None), "someone else's port");
        let running = Some("http://localhost:4100");
        assert!(local.enters("http://localhost:4100", running));
        assert!(local.enters("http://loja.localhost:4100", running));
        assert!(!local.enters("http://localhost:4101", running));
        assert!(!local.enters("https://localhost.evil.com:4100", running));
        let site = account(&["https://homolog.loja.com/entrar"]);
        assert!(site.enters("https://homolog.loja.com", None));
        for other in [
            "https://loja.com",
            "https://homolog.loja.com.evil.com",
            "https://homolog.loja.com:8443",
            "http://homolog.loja.com",
        ] {
            assert!(!site.enters(other, None), "{other}");
        }
        assert!(!site.enters("http://localhost:4100", running), "not for this computer");
    }
}
