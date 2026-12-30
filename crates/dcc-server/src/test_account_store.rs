//! Where this computer keeps the projects' test accounts
//! (`dcc_infra::test_accounts`): one store for the person's screen, which
//! writes them, and for the test that signs in with one.

use std::sync::{Arc, OnceLock};

use dcc_core::ports::CredentialStore;

pub fn store() -> Arc<dyn CredentialStore> {
    static STORE: OnceLock<Arc<dyn CredentialStore>> = OnceLock::new();
    STORE.get_or_init(open).clone()
}

#[cfg(not(test))]
fn open() -> Arc<dyn CredentialStore> {
    use dcc_infra::credential_store::SystemCredentialStore;
    let service = dcc_infra::test_accounts::TEST_ACCOUNT_SERVICE;
    Arc::new(SystemCredentialStore::new(service).unwrap_or_default())
}

/// Tests never touch the person's Keychain.
#[cfg(test)]
fn open() -> Arc<dyn CredentialStore> {
    Arc::new(dcc_infra::credential_store::InMemoryCredentialStore::default())
}
