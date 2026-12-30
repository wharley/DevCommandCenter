//! Which logins a page opens with: the person's own, shared by every task,
//! or a project's test profile, where an agent tests as a person would and
//! the person signs in once with a test account. A page keeps the one it was
//! made with; its sign-in windows take the same (`popup`).

/// The person's own store: every page that is not a test.
pub(crate) const PERSONAL: [u8; 16] = [
    0x3d, 0xc1, 0x8e, 0x52, 0x07, 0x6a, 0x4f, 0x19, 0x9b, 0x2e, 0xd4, 0x61, 0xa8, 0x35, 0x7c, 0x0f,
];

/// The WebKit store for `profile` (a project's id), always the same one.
pub(crate) fn store_identifier(profile: Option<&str>) -> [u8; 16] {
    let Some(project) = profile.filter(|project| !project.is_empty()) else {
        return PERSONAL;
    };
    // FNV-1a, 128 bits: a stable name, not a secret.
    let mut hash: u128 = 0x6c62_272e_07bb_0142_62b8_2175_6295_c58d;
    for byte in b"dcc-test-profile:".iter().chain(project.as_bytes()) {
        hash = (hash ^ u128::from(*byte)).wrapping_mul(0x0100_0000_0000_0000_0000_013b);
    }
    *uuid::Builder::from_random_bytes(hash.to_be_bytes())
        .into_uuid()
        .as_bytes()
}

/// The profile's data directory off macOS.
#[cfg(not(target_os = "macos"))]
pub(crate) fn directory(profile: Option<&str>) -> std::path::PathBuf {
    match profile.filter(|project| !project.is_empty()) {
        None => crate::prefs::native_file("browser-profile"),
        Some(_) => crate::prefs::native_file("browser-test-profiles")
            .join(uuid::Uuid::from_bytes(store_identifier(profile)).to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_project_tests_apart_from_the_persons_logins() {
        assert_eq!(store_identifier(None), PERSONAL);
        assert_eq!(store_identifier(Some("")), PERSONAL);
        let one = store_identifier(Some("p-1"));
        assert_eq!(one, store_identifier(Some("p-1")), "the same every time");
        assert_ne!(one, store_identifier(Some("p-2")));
        assert_ne!(one, PERSONAL);
    }
}
