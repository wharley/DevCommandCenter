//! The apps an agent names in `dcc_computer_request_control` (`apps`): a
//! bundle id (`com.google.Chrome`) or the name the Mac shows
//! (`Google Chrome`), either case. A task's approval covers a request only
//! when every app named is already in it; otherwise the person is asked
//! again, with the card's choice starting at what was approved plus what the
//! agent named. The approval never grows without the person's answer.

use crate::computer_use_commands::ComputerTarget;

/// At most this many apps per request, as in the card.
pub const MAX_REQUESTED_APPS: usize = 16;
const MAX_APP_CHARS: usize = 255;

/// `apps` trimmed, without repeats. `Err` for an empty list, too many apps,
/// or a blank, overlong or control-character entry.
pub fn normalized_requested_apps(values: &[String]) -> Result<Vec<String>, String> {
    if values.is_empty() || values.len() > MAX_REQUESTED_APPS {
        return Err("apps must name between one and sixteen applications".to_string());
    }
    let mut apps: Vec<String> = Vec::with_capacity(values.len());
    for value in values {
        let value = value.trim();
        if value.is_empty()
            || value.chars().count() > MAX_APP_CHARS
            || value.chars().any(char::is_control)
        {
            return Err("apps entries must be application names or bundle ids".to_string());
        }
        if !apps.iter().any(|app| app.eq_ignore_ascii_case(value)) {
            apps.push(value.to_string());
        }
    }
    Ok(apps)
}

/// Whether `requested` names the app with this bundle id and name.
pub fn names_app(requested: &str, bundle_id: &str, name: &str) -> bool {
    let requested = requested.trim();
    let requested = requested.strip_suffix(".app").unwrap_or(requested);
    requested.eq_ignore_ascii_case(bundle_id) || requested.eq_ignore_ascii_case(name.trim())
}

/// Whether every app in `requested` is one of `approved` (bundle ids): by
/// bundle id directly, or by the name of an open window whose app is
/// approved. An app named that is not open and not an approved bundle id is
/// not covered, so the person is asked.
pub fn covered_by(requested: &[String], approved: &[String], targets: &[ComputerTarget]) -> bool {
    requested.iter().all(|app| {
        approved
            .iter()
            .any(|bundle| app.trim().eq_ignore_ascii_case(bundle))
            || targets.iter().any(|target| {
                approved.iter().any(|bundle| bundle == &target.bundle_id)
                    && names_app(app, &target.bundle_id, &target.name)
            })
    })
}

/// The bundle ids among `apps` (bundle id, name) that `requested` names, in
/// `apps`' order: the apps a card starts checked at.
pub fn requested_bundle_ids<'a>(
    requested: &[String],
    apps: impl IntoIterator<Item = (&'a str, &'a str)>,
) -> Vec<String> {
    apps.into_iter()
        .filter(|(bundle_id, name)| {
            requested
                .iter()
                .any(|named| names_app(named, bundle_id, name))
        })
        .take(MAX_REQUESTED_APPS)
        .map(|(bundle_id, _)| bundle_id.to_string())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target(bundle_id: &str, name: &str) -> ComputerTarget {
        ComputerTarget {
            bundle_id: bundle_id.into(),
            name: name.into(),
            pid: 1,
            window_id: 1,
            title: String::new(),
            x: 0.0,
            y: 0.0,
            width: 100.0,
            height: 100.0,
        }
    }

    #[test]
    fn normalizes_and_rejects() {
        assert_eq!(
            normalized_requested_apps(&[" Google Chrome ".into(), "google chrome".into()]).unwrap(),
            vec!["Google Chrome".to_string()]
        );
        assert!(normalized_requested_apps(&[]).is_err());
        assert!(normalized_requested_apps(&["  ".into()]).is_err());
        assert!(normalized_requested_apps(&["a\nb".into()]).is_err());
        assert!(normalized_requested_apps(&vec!["x".to_string(); 17]).is_err());
    }

    #[test]
    fn names_by_bundle_or_name() {
        assert!(names_app(
            "com.google.Chrome",
            "com.google.Chrome",
            "Google Chrome"
        ));
        assert!(names_app(
            "google chrome",
            "com.google.Chrome",
            "Google Chrome"
        ));
        assert!(names_app(
            "Google Chrome.app",
            "com.google.Chrome",
            "Google Chrome"
        ));
        assert!(!names_app("Chrome", "com.google.Chrome", "Google Chrome"));
    }

    #[test]
    fn requested_bundle_ids_keep_the_list_order() {
        let apps = [
            ("com.apple.finder", "Finder"),
            ("com.google.Chrome", "Google Chrome"),
            ("company.thebrowser.dia", "Dia"),
        ];
        assert_eq!(
            requested_bundle_ids(
                &["Dia".into(), "google chrome".into(), "Safari".into()],
                apps
            ),
            vec![
                "com.google.Chrome".to_string(),
                "company.thebrowser.dia".to_string()
            ]
        );
        assert!(requested_bundle_ids(&[], apps).is_empty());
    }

    #[test]
    fn covered_only_when_every_app_is_approved() {
        let targets = vec![
            target("company.thebrowser.dia", "Dia"),
            target("com.google.Chrome", "Google Chrome"),
        ];
        let approved = vec!["company.thebrowser.dia".to_string()];
        assert!(covered_by(&["Dia".into()], &approved, &targets));
        assert!(covered_by(
            &["company.thebrowser.dia".into()],
            &approved,
            &targets
        ));
        assert!(!covered_by(&["Google Chrome".into()], &approved, &targets));
        assert!(!covered_by(
            &["Dia".into(), "Google Chrome".into()],
            &approved,
            &targets
        ));
        // Not open and not an approved bundle id: ask.
        assert!(!covered_by(&["Safari".into()], &approved, &[]));
    }
}
