//! A machine task's page behind the Browser's bar: it lives in the
//! machine's browser, and this is what the bar and the agent's context ask
//! of it (`Page`), sent as acts one after another. The picture and what
//! the person does on it are `machine_view`'s.

use std::cell::{Cell, RefCell};
use std::sync::mpsc;

use futures::channel::mpsc::UnboundedSender;
use futures::channel::oneshot;
use gpui::{Bounds, Pixels};
use serde_json::{Value, json};

use super::page::Page;
use crate::data::machine_page::{self, Scope, ViewEvent, Viewer};

/// What an act's answer goes to.
pub type Reply = oneshot::Sender<Result<Value, String>>;

struct Job {
    acts: Vec<Value>,
    reply: Option<Reply>,
}

pub struct MachinePage {
    pub scope: Scope,
    jobs: mpsc::Sender<Job>,
    events: UnboundedSender<ViewEvent>,
    /// The page's address as the machine last said.
    pub url: RefCell<Option<String>>,
    /// Opened on the first start only: the address asked for, and where a
    /// tab showing nothing yet goes.
    start: RefCell<Option<(Option<String>, Option<String>)>>,
    /// The address it was opened for: where it goes if the machine was out
    /// of reach before showing anything.
    asked: Option<String>,
    /// The page's size, the panel's in logical pixels.
    size: Cell<Option<(u32, u32)>>,
    shown: Cell<bool>,
    viewer: RefCell<Option<Viewer>>,
}

impl MachinePage {
    pub fn new(
        scope: Scope,
        url: Option<String>,
        fallback: Option<String>,
        events: UnboundedSender<ViewEvent>,
    ) -> Self {
        let (jobs, queue) = mpsc::channel::<Job>();
        let sender = scope.clone();
        let asked = url.clone().or_else(|| fallback.clone());
        std::thread::spawn(move || run_jobs(&sender, &queue));
        Self {
            scope,
            jobs,
            events,
            url: RefCell::new(None),
            start: RefCell::new(Some((url, fallback))),
            asked,
            size: Cell::new(None),
            shown: Cell::new(false),
            viewer: RefCell::new(None),
        }
    }

    /// Acts in order; `reply` hears the machine's answer.
    pub fn act(&self, acts: Vec<Value>, reply: Option<Reply>) {
        let _ = self.jobs.send(Job { acts, reply });
    }

    /// Watching starts once the panel has a size and shows.
    fn watch(&self) {
        let Some(size) = self.size.get() else {
            return;
        };
        if !self.shown.get() || self.viewer.borrow().is_some() {
            return;
        }
        // Shown again: the page as the machine kept it, else the last one
        // here (the machine may have restarted while this was hidden).
        let (url, fallback) = self
            .start
            .borrow_mut()
            .take()
            .unwrap_or_else(|| (None, self.url().or_else(|| self.asked.clone())));
        *self.viewer.borrow_mut() = Some(machine_page::view(
            self.scope.clone(),
            size,
            url,
            fallback,
            self.events.clone(),
        ));
    }

    /// Watching again once the stream ended: on the page as the machine
    /// kept it, else on `last` (the machine closed it meanwhile).
    pub fn rewatch(&self, last: Option<String>) {
        self.viewer.borrow_mut().take();
        *self.start.borrow_mut() = Some((None, last.or_else(|| self.asked.clone())));
        self.watch();
    }
}

/// Sends the acts one request at a time; what piled up meanwhile goes in
/// the next one, a run of pointer moves as its last.
fn run_jobs(scope: &Scope, queue: &mpsc::Receiver<Job>) {
    while let Ok(first) = queue.recv() {
        let mut jobs = vec![first];
        jobs.extend(queue.try_iter());
        let mut acts: Vec<Value> = Vec::new();
        let mut replies = Vec::new();
        for job in jobs {
            for act in job.acts {
                let hover = |act: &Value| act["type"] == "mouse" && act["action"] == "move";
                if hover(&act) && acts.last().is_some_and(hover) {
                    acts.pop();
                }
                acts.push(act);
            }
            replies.extend(job.reply);
        }
        let answer = scope.act(&acts).map_err(|error| error.to_string());
        for reply in replies {
            let _ = reply.send(answer.clone());
        }
    }
}

impl Page for MachinePage {
    fn load_url(&self, url: &str) {
        self.act(vec![json!({ "type": "navigate", "url": url })], None);
    }

    fn reload(&self) {
        self.act(vec![json!({ "type": "reload" })], None);
    }

    /// The panel's room: the page there takes its size.
    fn set_bounds(&self, bounds: Bounds<Pixels>) {
        let size = (
            f32::from(bounds.size.width).round().max(1.0) as u32,
            f32::from(bounds.size.height).round().max(1.0) as u32,
        );
        let before = self.size.replace(Some(size));
        if self.viewer.borrow().is_some() && before != Some(size) {
            self.act(
                vec![json!({ "type": "resize", "width": size.0, "height": size.1 })],
                None,
            );
        }
        self.watch();
    }

    /// The machine lays its own page out.
    fn set_zoom(&self, _: f64) {}

    /// Hidden, nobody watches: the machine stops drawing for it.
    fn set_visible(&self, visible: bool) {
        self.shown.set(visible);
        if visible {
            self.watch();
        } else {
            self.viewer.borrow_mut().take();
        }
    }

    fn url(&self) -> Option<String> {
        self.url.borrow().clone()
    }

    fn blur(&self) {}

    fn evaluate(&self, script: &str, reply: oneshot::Sender<String>) {
        let (answer, back) = oneshot::channel();
        self.act(
            vec![json!({ "type": "evaluate", "script": script })],
            Some(answer),
        );
        std::thread::spawn(move || {
            if let Ok(Ok(answer)) = futures::executor::block_on(back)
                && let Some(value) = answer["evaluated"].as_str()
            {
                let _ = reply.send(value.to_string());
            }
        });
    }

    /// The machine's agents act there themselves.
    fn click(&self, _x: f64, _y: f64) -> bool {
        false
    }

    fn press(&self, _key: &str) -> bool {
        false
    }

    fn snapshot(&self, reply: oneshot::Sender<Result<Vec<u8>, String>>) {
        let _ = reply.send(Err("the page is on the machine".into()));
    }

    /// The machine keeps its own logins.
    fn set_cookies(
        &self,
        cookies: Vec<dcc_infra::browser_sessions::PreparedSessionCookie>,
        reply: oneshot::Sender<(usize, usize)>,
    ) {
        let _ = reply.send((0, cookies.len()));
    }
}
