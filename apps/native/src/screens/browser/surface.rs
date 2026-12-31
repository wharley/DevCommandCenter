//! The Browser of a task's conversation (`WorkspaceBrowserSurface`): it
//! opens on the URL asked for, else the scope's last one (kept 30 days,
//! without query, fragment or credentials), else Google; the address bar
//! goes through the omnibox and the URL policy; what the page reports —
//! loading, its URL, its title — shows above it.

use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use dcc_core::domain::browser::{
    LOCATION_TTL_MS, sanitize_location_url, select_open_url, validate_browser_url,
};
use futures::StreamExt;
use futures::channel::mpsc::{UnboundedSender, unbounded};
use gpui::{AppContext, Context, Entity, EventEmitter, Subscription, Task, Window};

use super::address;
use super::machine_port::is_own_server;
use super::page::{Page, PageEvent, WryPage};
use crate::ui::text_input::{TextInput, TextInputEvent};

/// How often a single-page app's URL is read again (it moves without a load).
const URL_WATCH: Duration = Duration::from_secs(1);
/// How long the window has to draw a new surface.
const UNDRAWN_WAIT: Duration = Duration::from_secs(2);

/// Builds the page in a window (the real one, or a fake in tests).
pub type PageFactory = Rc<
    dyn Fn(
        &Window,
        &str,
        Option<&str>,
        UnboundedSender<PageEvent>,
    ) -> Result<Rc<dyn Page>, String>,
>;

pub fn wry_pages() -> PageFactory {
    Rc::new(|window, url, profile, events| {
        WryPage::new(window, url, profile, events).map(|page| Rc::new(page) as Rc<dyn Page>)
    })
}

/// What a Browser opens for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BrowserRequest {
    pub workspace_id: String,
    pub session_id: Option<String>,
    /// An address to open (a local server found in a terminal), else the last.
    pub initial_url: Option<String>,
    /// The task's machine is opening `initial_url` itself: the panel only
    /// watches it.
    pub opened_there: bool,
    /// The project whose test profile the page uses; none for the person's
    /// own logins.
    pub test_profile: Option<String>,
}

pub enum BrowserEvent {
    Closed,
    /// "Enviar contexto da página ao agente": the envelope for the composer.
    SendToAgent(String),
    /// "Coletar": the `<browser_evidence>` block for the composer.
    SendEvidence(String),
    /// The desktop knows this Browser: its lifecycle token.
    Ready(u64),
    /// Its agent ran an operation on the page (the task's row shows it).
    AgentAtWork,
    /// "Abrir Preparar a máquina": the machine whose browser is not ready.
    PrepareMachine(String),
}

/// Each Browser opened is a lifecycle of its own (the map ids say which).
static LIFECYCLES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as i64)
        .unwrap_or_default()
}

pub struct BrowserSurface {
    pub request: BrowserRequest,
    pub(super) address: Entity<TextInput>,
    pub url: Option<String>,
    pub title: Option<String>,
    pub loading: bool,
    pub error: Option<String>,
    /// The URL the page opens on, until it exists.
    pub(super) pending: Option<String>,
    pub(super) page: Option<Rc<dyn Page>>,
    make_page: PageFactory,
    events: Option<UnboundedSender<PageEvent>>,
    /// Whether the page shows now (it hides under overlays and drags).
    pub(crate) shown: bool,
    /// Where it last showed, the size it keeps off screen.
    pub(super) last_bounds: Option<gpui::Bounds<gpui::Pixels>>,
    /// The width an agent asked the page for (`page_width`).
    pub(super) page_width: Option<u32>,
    pub(super) page_zoom: f64,
    /// Off screen but drawn, while its agent acts (`out_of_view`).
    pub(super) out_of_view: bool,
    /// Agent operations running on it out of view (none: the lease runs).
    pub(super) ops_in_flight: usize,
    pub(super) _out_of_view: Option<Task<()>>,
    /// The splitter is being dragged: the page stays out of the way.
    pub(super) force_hidden: bool,
    /// The page's context is being read for the agent.
    pub sending: bool,
    /// Pages finished loading, to tell a reply from an old page.
    pub(super) page_loads: u64,
    pub(super) lifecycle: u64,
    pub(super) map_generation: u64,
    pub(super) _context: Option<Task<()>>,
    /// "Sessões", while open.
    pub sessions: Option<super::sessions::SessionsDialog>,
    pub session_source: super::sessions::SessionSource,
    pub(super) session_openings: u64,
    /// The desktop's agents on this Browser (none without the desktop, and
    /// in tests).
    pub(super) bridge: Option<super::bridge::SurfaceBridge>,
    pub(super) bridge_api: Option<crate::data::desktop_api::DesktopApi>,
    /// The agent's control (`browser_control_status`).
    pub control: crate::data::browser_bridge::ControlStatus,
    pub(super) control_until: Option<std::time::Instant>,
    pub(super) control_busy: bool,
    pub(super) _control: Option<Task<()>>,
    /// The test account DCC is signing in with now (`sign_in.rs`).
    pub(super) signing_in: Option<String>,
    /// The test being recorded (`recording.rs`).
    pub(super) recording: Option<super::recording::Recording>,
    /// The evidence capture running, until collected.
    pub evidence: Option<super::evidence::Capture>,
    pub(super) evidence_busy: bool,
    pub(super) _evidence: Option<Task<()>>,
    pub(super) _evidence_tick: Option<Task<()>>,
    /// The machine a machine task's page lives on (its picture shows here).
    pub(super) machine_id: Option<String>,
    /// The machine's port of the first address is on this Mac already.
    pub(super) port_here: bool,
    /// Asked for with nothing drawn (`make_hidden_page`).
    pub(super) made_hidden: bool,
    pub(super) _port: Option<Task<()>>,
    pub machine: Option<super::machine_view::MachineState>,
    /// "Atividade do navegador".
    pub audit: super::audit::AuditPanel,
    db_path: PathBuf,
    _address_events: Subscription,
    _page_events: Option<Task<()>>,
    _url_watch: Option<Task<()>>,
    _restore: Option<Task<()>>,
}

impl EventEmitter<BrowserEvent> for BrowserSurface {}

impl BrowserSurface {
    pub fn new(
        request: BrowserRequest,
        make_page: PageFactory,
        db_path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let placeholder = crate::i18n::Translate::t(&**cx, "browser.addressPlaceholder");
        let address = cx.new(|cx| TextInput::new(window, cx).with_placeholder(placeholder));
        let address_events = cx.subscribe(&address, |surface, _, event, cx| {
            if *event == TextInputEvent::Submitted {
                surface.navigate(cx);
            }
        });
        // Tests never read the machines' task lists.
        let machine_id = if cfg!(test) {
            None
        } else {
            crate::data::task_place::TaskPlace::machine_of_task(&request.workspace_id)
        };
        let mut surface = Self {
            request,
            address,
            url: None,
            title: None,
            loading: true,
            error: None,
            pending: None,
            page: None,
            make_page,
            events: None,
            shown: false,
            last_bounds: None,
            page_width: None,
            page_zoom: 1.0,
            out_of_view: false,
            ops_in_flight: 0,
            _out_of_view: None,
            force_hidden: false,
            sending: false,
            page_loads: 0,
            lifecycle: LIFECYCLES.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1,
            map_generation: 0,
            _context: None,
            sessions: None,
            session_source: super::sessions::SessionSource::real(),
            session_openings: 0,
            bridge: None,
            bridge_api: if cfg!(test) {
                None
            } else {
                crate::data::desktop_api::DesktopApi::load()
            },
            control: Default::default(),
            control_until: None,
            control_busy: false,
            _control: None,
            signing_in: None,
            recording: None,
            evidence: None,
            evidence_busy: false,
            _evidence: None,
            _evidence_tick: None,
            machine_id,
            port_here: false,
            made_hidden: false,
            _port: None,
            machine: None,
            audit: Default::default(),
            db_path,
            _address_events: address_events,
            _page_events: None,
            _url_watch: None,
            _restore: None,
        };
        surface.choose_url(cx);
        surface
    }

    /// `select_browser_open_url`: what was asked, else (restoring) the
    /// scope's last URL, else the default.
    fn choose_url(&mut self, cx: &mut Context<Self>) {
        let request = self.request.clone();
        let db_path = self.db_path.clone();
        self._restore = Some(cx.spawn(async move |this, cx| {
            let stored = if request.initial_url.is_none() {
                cx.background_executor()
                    .spawn(async move {
                        dcc_infra::db::SqliteSessionRepo::open(&db_path)
                            .ok()?
                            .load_browser_location(
                                &request.workspace_id,
                                request.session_id.as_deref(),
                                now_ms(),
                            )
                            .ok()
                            .flatten()
                    })
                    .await
            } else {
                None
            };
            let _ = this.update(cx, |surface, cx| {
                match select_open_url(
                    surface.request.initial_url.as_deref(),
                    None,
                    stored,
                    surface.request.initial_url.is_none(),
                ) {
                    Ok(url) => {
                        let url = url.to_string();
                        surface.set_address(&url, cx);
                        surface.pending = Some(url);
                    }
                    Err(error) => {
                        surface.loading = false;
                        surface.error = Some(error);
                    }
                }
                cx.notify();
            });
        }));
    }

    #[cfg(test)]
    pub(crate) fn has_page(&self) -> bool {
        self.page.is_some()
    }

    /// The page of a task that is not on screen, made without a drawing of
    /// its surface, at the size its agent works on.
    pub(crate) fn make_hidden_page(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(url) = self.request.initial_url.clone() else {
            return;
        };
        self._restore = None;
        self.made_hidden = true;
        match select_open_url(Some(&url), None, None, false) {
            Ok(url) => {
                let url = url.to_string();
                self.set_address(&url, cx);
                self.pending = Some(url);
                self.ensure_page(window, cx);
                self.place_out_of_view();
            }
            Err(error) => {
                self.loading = false;
                self.error = Some(error);
            }
        }
    }

    /// With the screen locked or asleep nothing is drawn, and a test would
    /// wait for a page that is only made then.
    pub(crate) fn make_page_undrawn(&mut self, window: &Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(UNDRAWN_WAIT).await;
            let _ = this.update_in(cx, |surface, window, cx| {
                if surface.page.is_none() && surface.error.is_none() {
                    surface.make_hidden_page(window, cx);
                }
            });
        })
        .detach();
    }

    /// The page, made the first time the surface is drawn in a window.
    pub(super) fn ensure_page(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.page.is_some() {
            return;
        }
        let Some(url) = self.pending.take() else {
            return;
        };
        if let Some(machine) = self.machine_id.clone() {
            if self.request.opened_there {
                self.open_machine_page(machine, url, false, cx);
                return;
            }
            if is_own_server(&url) && !self.port_here {
                self.bring_port_for_page(url, window, cx);
                return;
            }
        }
        // WebKitGTK needs GTK, started once and run between GPUI's frames.
        #[cfg(all(target_os = "linux", not(test)))]
        if let Err(error) = super::linux::ensure_gtk(cx) {
            self.loading = false;
            self.error = Some(error);
            return;
        }
        let (sender, mut receiver) = unbounded::<PageEvent>();
        let profile = self.request.test_profile.clone();
        match (self.make_page)(window, &url, profile.as_deref(), sender.clone()) {
            Ok(page) => {
                self.page = Some(page);
                self.events = Some(sender);
                self.attach_bridge(url.clone(), cx);
                self._page_events = Some(cx.spawn(async move |this, cx| {
                    while let Some(event) = receiver.next().await {
                        if this
                            .update(cx, |surface, cx| surface.on_page_event(event, cx))
                            .is_err()
                        {
                            break;
                        }
                    }
                }));
                self.watch_url(cx);
            }
            Err(error) => {
                self.loading = false;
                self.error = Some(error);
            }
        }
    }

    /// A single-page app's address moves without a load.
    fn watch_url(&mut self, cx: &mut Context<Self>) {
        self._url_watch = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(URL_WATCH).await;
                let alive = this.update(cx, |surface, cx| {
                    let Some(url) = surface.page.as_ref().and_then(|page| page.url()) else {
                        return;
                    };
                    if !surface.loading
                        && surface.url.as_deref() != Some(url.as_str())
                        && validate_browser_url(&url).is_ok()
                    {
                        surface.url = Some(url.clone());
                        surface.set_address(&url, cx);
                        surface.report(crate::data::browser_bridge::PageReport::Url(url));
                        cx.notify();
                    }
                });
                if alive.is_err() {
                    return;
                }
            }
        }));
    }

    pub(super) fn on_page_event(&mut self, event: PageEvent, cx: &mut Context<Self>) {
        match event {
            PageEvent::Loading(url) => {
                self.loading = true;
                self.error = None;
                self.set_address(&url, cx);
                self.report(crate::data::browser_bridge::PageReport::Loading(
                    url.clone(),
                ));
                self.url = Some(url);
            }
            PageEvent::Loaded(url) => {
                self.loading = false;
                self.page_loads += 1;
                self.set_address(&url, cx);
                self.persist(&url, cx);
                self.report(crate::data::browser_bridge::PageReport::Loaded(url.clone()));
                self.url = Some(url);
            }
            PageEvent::Title(title) => {
                self.report(crate::data::browser_bridge::PageReport::Title(
                    title.clone(),
                ));
                self.title = (!title.trim().is_empty()).then_some(title);
            }
            PageEvent::Downloaded(staged) => {
                super::download::ask(staged, cx);
                return;
            }
        }
        cx.notify();
    }

    /// `persist_browser_location`: the scope's last URL, sanitized.
    fn persist(&self, url: &str, cx: &mut Context<Self>) {
        let Some(safe) = sanitize_location_url(url) else {
            return;
        };
        let request = self.request.clone();
        let db_path = self.db_path.clone();
        cx.background_executor()
            .spawn(async move {
                let saved = now_ms();
                let result = dcc_infra::db::SqliteSessionRepo::open(&db_path).and_then(|repo| {
                    repo.save_browser_location(
                        &request.workspace_id,
                        request.session_id.as_deref(),
                        &safe,
                        saved,
                        saved + LOCATION_TTL_MS,
                    )
                });
                if let Err(error) = result {
                    eprintln!("[dcc-native] browser location: {error}");
                }
            })
            .detach();
    }

    pub(super) fn set_address(&self, url: &str, cx: &mut Context<Self>) {
        self.address
            .update(cx, |input, cx| input.set_text(url.to_string(), cx));
    }

    /// The address bar's Enter (`handleNavigate`).
    pub fn navigate(&mut self, cx: &mut Context<Self>) {
        let typed = self.address.read(cx).text().to_string();
        let url = address::resolve(&typed);
        if url.is_empty() {
            return;
        }
        self.set_address(&url, cx);
        match validate_browser_url(&url) {
            Ok(url) if self.needs_port(url.as_str()) => {
                self.error = None;
                self.loading = true;
                self.bring_port_to_go(url.to_string(), cx);
            }
            Ok(url) => {
                self.error = None;
                self.loading = true;
                match &self.page {
                    Some(page) => page.load_url(url.as_str()),
                    None => self.pending = Some(url.to_string()),
                }
            }
            Err(error) => self.error = Some(error),
        }
        cx.notify();
    }

    pub fn reload(&mut self, cx: &mut Context<Self>) {
        if let Some(page) = &self.page {
            self.loading = true;
            self.error = None;
            page.reload();
            cx.notify();
        }
    }

    /// The splitter's drag keeps the page out of the way (`forceOccluded`).
    pub fn set_force_hidden(&mut self, hidden: bool, cx: &mut Context<Self>) {
        if self.force_hidden != hidden {
            self.force_hidden = hidden;
            cx.notify();
        }
    }

    /// Shows or hides the page, telling it only when that changes. Before
    /// the page is made (the scope's last URL still on its way) nothing
    /// counts as shown: the page is made hidden, and the first frame after
    /// must show it.
    pub fn show_page(&mut self, visible: bool) {
        if self.shown == visible || self.page.is_none() {
            return;
        }
        self.shown = visible;
        if visible {
            // Back on screen: its own bounds are already set.
            self.out_of_view = false;
            self.ops_in_flight = 0;
            self._out_of_view = None;
        }
        if let Some(page) = &self.page {
            page.set_visible(visible);
        }
        self.report(crate::data::browser_bridge::PageReport::Visibility(visible));
    }

    /// The page goes and what it reported to with it; the surface stays.
    pub(super) fn leave_page(&mut self) {
        self.show_page(false);
        if let Some(page) = self.page.take() {
            page.blur();
            page.set_visible(false);
        }
        self.bridge = None;
        self.events = None;
        self._page_events = None;
        self._url_watch = None;
        self.shown = false;
        self.error = None;
    }

    pub fn close(&mut self, cx: &mut Context<Self>) {
        self.show_page(false);
        crate::ui::occlusion::page_closed(cx.entity_id(), cx);
        cx.emit(BrowserEvent::Closed);
    }
}

impl Drop for BrowserSurface {
    fn drop(&mut self) {
        if let Some(page) = &self.page {
            page.blur();
            page.set_visible(false);
        }
    }
}
