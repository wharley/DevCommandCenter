//! Unsent prompts, one per conversation, in `composer-drafts.json` (the
//! desktop keeps its own in the webview; the two apps don't share drafts).
//! Every composer of the app (the main window's, the quick one, a floating
//! conversation's) holds the same drafts, so none saves over another's.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::Duration;

use gpui::{App, Global};

use crate::prefs;

const FILE: &str = "composer-drafts.json";
/// Writes wait for typing to pause this long.
const SAVE_DELAY: Duration = Duration::from_millis(400);

static GENERATION: AtomicU64 = AtomicU64::new(0);

/// Set as a draft changes: a conversation open in two windows shows the
/// same unsent words in both.
pub struct Changed;

impl Global for Changed {}

#[derive(Clone, Default)]
pub struct Drafts(Arc<Mutex<HashMap<String, String>>>);

impl Drafts {
    /// The app's drafts; a test's composer has its own.
    pub fn open() -> Self {
        static SHARED: OnceLock<Drafts> = OnceLock::new();
        if cfg!(test) {
            return Self::default();
        }
        SHARED
            .get_or_init(|| Self(Arc::new(Mutex::new(load()))))
            .clone()
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<String, String>> {
        self.0.lock().unwrap_or_else(|broken| broken.into_inner())
    }

    pub fn get(&self, key: &str) -> Option<String> {
        self.lock().get(key).cloned()
    }

    /// Keeps `text`, or nothing when it is blank; whether it changed.
    pub fn set(&self, key: String, text: String) -> bool {
        if text.trim().is_empty() {
            return self.take(&key).is_some();
        }
        self.lock().insert(key, text.clone()) != Some(text)
    }

    pub fn take(&self, key: &str) -> Option<String> {
        self.lock().remove(key)
    }

    /// Tells the other composers and saves once typing pauses; a newer save
    /// replaces a pending one.
    pub fn save_later(&self, cx: &mut App) {
        cx.set_global(Changed);
        let generation = GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
        let executor = cx.background_executor().clone();
        let drafts = self.clone();
        executor
            .clone()
            .spawn(async move {
                executor.timer(SAVE_DELAY).await;
                if GENERATION.load(Ordering::SeqCst) == generation {
                    let now = drafts.lock().clone();
                    write(&now);
                }
            })
            .detach();
    }
}

fn load() -> HashMap<String, String> {
    std::fs::read_to_string(prefs::native_file(FILE))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

fn write(drafts: &HashMap<String, String>) {
    if cfg!(test) {
        return;
    }
    let path = prefs::native_file(FILE);
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    match serde_json::to_string(drafts) {
        Ok(text) => {
            if let Err(error) = std::fs::write(&path, text) {
                eprintln!("[dcc-native] could not save the drafts: {error}");
            }
        }
        Err(error) => eprintln!("[dcc-native] could not save the drafts: {error}"),
    }
}
