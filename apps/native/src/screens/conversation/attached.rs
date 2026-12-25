//! Where this Mac has a file a message attached: its path, or the copy kept
//! of it (`attachment_folder::found`), in a task of this Mac; in a machine's, the copy read from there
//! (`data::machine_attachment`), asked the first time the message shows.

use std::collections::HashMap;
use std::path::Path;
use std::time::{Duration, Instant};

use gpui::{Context, Global};

use super::ConversationView;
use crate::data::machine_attachment;
use crate::data::task_place::TaskPlace;

/// A file the machine did not give is asked again after this.
const ASK_AGAIN: Duration = Duration::from_secs(60);

enum Copy {
    Asking,
    Here(String),
    Missing(Instant),
}

/// By conversation and path on the machine.
#[derive(Default)]
struct Copies(HashMap<(String, String), Copy>);

impl Global for Copies {}

pub(crate) fn found(path: &str) -> String {
    let found = dcc_infra::attachment_folder::found(Path::new(path));
    found.to_string_lossy().to_string()
}

/// The path to show `path` from; `None` while it is on its way, or gone.
pub(super) fn here(
    view: &ConversationView,
    path: &str,
    cx: &mut Context<ConversationView>,
) -> Option<String> {
    if view.machine.is_none() {
        return Some(found(path));
    }
    let session = view.data.as_ref()?.session_id.clone()?;
    let key = (session, path.to_string());
    match cx.default_global::<Copies>().0.get(&key) {
        Some(Copy::Here(copy)) => return Some(copy.clone()),
        Some(Copy::Asking) => return None,
        Some(Copy::Missing(at)) if at.elapsed() < ASK_AGAIN => return None,
        Some(Copy::Missing(_)) | None => {}
    }
    cx.global_mut::<Copies>()
        .0
        .insert(key.clone(), Copy::Asking);
    cx.spawn(async move |view, cx| {
        let (session, path) = key.clone();
        let copy = cx
            .background_executor()
            .spawn(async move {
                // A message from before files went along names this Mac's.
                if Path::new(&path).is_file() {
                    return Some(path);
                }
                let api = TaskPlace::api_of_session(&session).ok()?;
                machine_attachment::fetch(&api, &session, &path)
                    .map(|copy| copy.to_string_lossy().to_string())
            })
            .await;
        let _ = view.update(cx, |_, cx| {
            let copy = copy.map_or_else(|| Copy::Missing(Instant::now()), Copy::Here);
            cx.global_mut::<Copies>().0.insert(key, copy);
            cx.notify();
        });
    })
    .detach();
    None
}
