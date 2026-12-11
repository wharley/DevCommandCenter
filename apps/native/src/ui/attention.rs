//! An agent's request waiting on the person, only while they are in another
//! app (the desktop's `agent_request_attention`): the Dock icon bounces once
//! and a system notification names it. The caller passes the text, already
//! in the person's language.

/// The notification's title and body, cut like the desktop's (120 and 240
/// characters).
pub fn clipped(title: &str, body: &str) -> (String, String) {
    (
        title.chars().take(120).collect(),
        body.chars().take(240).collect(),
    )
}

pub fn request_attention(title: &str, body: &str) {
    #[cfg(not(test))]
    {
        if app_is_active() {
            return;
        }
        bounce();
        let (title, body) = clipped(title, body);
        // Posting can wait on the system; never on the UI thread.
        std::thread::spawn(move || notify(&title, &body));
    }
    #[cfg(test)]
    record(title, body, true);
}

/// A system notification while the person is in another app, without
/// bouncing the Dock: news that can wait, unlike a waiting agent.
pub fn notify_away(title: &str, body: &str) {
    #[cfg(not(test))]
    {
        if app_is_active() {
            return;
        }
        let (title, body) = clipped(title, body);
        std::thread::spawn(move || notify(&title, &body));
    }
    #[cfg(test)]
    record(title, body, false);
}

/// An agent's notice in the system, with its face: a request bounces the
/// Dock, news does not. Nothing while DCC is in front.
pub fn notify_agent(title: &str, body: &str, asks: bool, face: Option<crate::agent::FaceFile>) {
    #[cfg(not(test))]
    {
        if app_is_active() {
            return;
        }
        if asks {
            bounce();
        }
        let (title, body) = clipped(title, body);
        // Drawing the face and posting can wait; never on the UI thread.
        std::thread::spawn(move || {
            let image = face.and_then(|face| face.path());
            notify_with(&title, &body, image.as_deref());
        });
    }
    #[cfg(test)]
    {
        let _ = face;
        record(title, body, asks);
    }
}

#[cfg(test)]
thread_local! {
    static SENT: std::cell::RefCell<Vec<(String, String, bool)>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Tests post nothing; what would have been posted is kept here.
#[cfg(test)]
fn record(title: &str, body: &str, bounced: bool) {
    SENT.with(|sent| {
        sent.borrow_mut()
            .push((title.to_string(), body.to_string(), bounced))
    });
}

/// What would have been posted, as `(title, body, bounced)`, taken.
#[cfg(test)]
pub fn take_sent() -> Vec<(String, String, bool)> {
    SENT.with(|sent| std::mem::take(&mut *sent.borrow_mut()))
}

#[cfg(all(target_os = "macos", not(test)))]
fn app_is_active() -> bool {
    use objc2::MainThreadMarker;
    use objc2_app_kit::NSApplication;
    MainThreadMarker::new().is_some_and(|mtm| NSApplication::sharedApplication(mtm).isActive())
}

#[cfg(all(not(target_os = "macos"), not(test)))]
fn app_is_active() -> bool {
    false
}

#[cfg(all(target_os = "macos", not(test)))]
fn bounce() {
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSApplication, NSRequestUserAttentionType};
    if let Some(mtm) = MainThreadMarker::new() {
        NSApplication::sharedApplication(mtm)
            .requestUserAttention(NSRequestUserAttentionType::InformationalRequest);
    }
}

#[cfg(all(not(target_os = "macos"), not(test)))]
fn bounce() {}

#[cfg(not(test))]
fn notify(title: &str, body: &str) {
    notify_with(title, body, None);
}

#[cfg(not(test))]
fn notify_with(title: &str, body: &str, image: Option<&std::path::Path>) {
    #[cfg(target_os = "macos")]
    {
        // Outside a bundle (`cargo run`) the system has no app to post
        // as; the Terminal stands in, as in the desktop's dev builds.
        use objc2_foundation::NSBundle;
        let identifier = NSBundle::mainBundle()
            .bundleIdentifier()
            .map(|id| id.to_string())
            .unwrap_or_else(|| "com.apple.Terminal".to_string());
        let _ = notify_rust::set_application(&identifier);
    }
    let mut notification = notify_rust::Notification::new();
    notification.summary(title).body(body).auto_icon();
    if let Some(image) = image.and_then(|path| path.to_str()) {
        notification.image_path(image);
    }
    let _ = notification.show();
}

#[cfg(test)]
mod tests {
    use super::clipped;

    #[test]
    fn the_notification_text_is_cut_like_the_desktop() {
        let (title, body) = clipped(&"t".repeat(130), &"é".repeat(250));
        assert_eq!(title.chars().count(), 120);
        assert_eq!(body.chars().count(), 240);
        let (title, body) = clipped("Abrir uma página?", "https://example.com");
        assert_eq!(title, "Abrir uma página?");
        assert_eq!(body, "https://example.com");
    }
}
