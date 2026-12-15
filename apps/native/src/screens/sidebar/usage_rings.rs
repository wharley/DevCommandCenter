//! The usage rings at the rail's foot (`docs/mockups/trilho-lateral.html`,
//! local; Synara's `AppRailUsage`): one per account of each enabled provider
//! that reports its plan, at most four, so a second account (pessoal and
//! Zedy) is seen without opening the picker. A ring holds what is left of
//! the account's tightest window, like a battery: green, then yellow, orange
//! and red as it runs out. An account other than the system login carries a
//! dot, and the tip names it. A click opens Uso. Read when the app opens and
//! every few minutes after, off the UI thread; the providers' own gates keep
//! the reads cheap.

use dcc_core::domain::provider::{ProviderAccountUsageState, ProviderUsageWindow};
use gpui::{
    AnyElement, Bounds, Context, Hsla, Pixels, SharedString, Window, canvas, div, point,
    prelude::*, px,
};

use super::{Sidebar, SidebarEvent};
use crate::data::desktop_api::DesktopApi;
use crate::data::provider_usage::{short_time, tightest};
use crate::i18n::{Args, I18n, Locale, Translate};
use crate::project::ProviderIcon;
use crate::theme::ActiveTheme;
use crate::ui::Tooltip;
use crate::ui::tooltip::Side;

/// How often the rings read the plans again.
const REFRESH_MS: i64 = 5 * 60 * 1000;
/// How soon a read the desktop could not answer (it is still starting) is
/// tried again.
const RETRY_MS: i64 = 30 * 1000;
const SIZE: f32 = 28.0;
const STROKE: f32 = 2.5;

/// At most this many rings (Synara's `MAX_RAIL_USAGE_ACCOUNTS`).
const MAX_RINGS: usize = 4;

/// An account's ring: its tightest window.
#[derive(Clone, Debug)]
pub struct UsageRing {
    pub provider: String,
    pub label: String,
    /// The account, `None` for the system login.
    pub account: Option<String>,
    /// The account's name, when the provider has more than one.
    pub account_label: Option<String>,
    pub window: ProviderUsageWindow,
}

#[derive(Default)]
pub(super) struct UsageRings {
    pub(super) rings: Vec<UsageRing>,
    /// When the last read started (`0`: never).
    read_at_ms: i64,
    /// A read has answered since the app opened.
    answered: bool,
}

impl Sidebar {
    /// Reads the plans again when the last read is old enough.
    pub(super) fn refresh_usage_rings(&mut self, now_ms: i64, cx: &mut Context<Self>) {
        if cfg!(test) || now_ms - self.usage_rings.read_at_ms < REFRESH_MS {
            return;
        }
        let Some(api) = DesktopApi::load() else {
            return;
        };
        self.usage_rings.read_at_ms = now_ms;
        cx.spawn(async move |this, cx| {
            let rings = cx
                .background_executor()
                .spawn(async move {
                    let providers = api.providers().ok()?;
                    let accounts = api.provider_accounts().unwrap_or_default();
                    let store = crate::data::provider_runtime::load();
                    let mut rings = Vec::new();
                    for provider in providers.iter().filter(|provider| {
                        provider.enabled && provider.capabilities.supports_account_usage
                    }) {
                        let mine = accounts
                            .iter()
                            .filter(|account| {
                                provider.capabilities.supports_accounts
                                    && account.provider_id == provider.id
                            })
                            .map(|account| (Some(account.id.clone()), Some(account.label.clone())));
                        let several = provider.capabilities.supports_accounts
                            && accounts
                                .iter()
                                .any(|account| account.provider_id == provider.id);
                        for (account, label) in std::iter::once((None, None)).chain(mine) {
                            if rings.len() == MAX_RINGS {
                                break;
                            }
                            let mut runtime = store.runtime_for(provider);
                            runtime.account_id = account.clone();
                            let Some(usage) = api
                                .provider_usage(&provider.id.0, Some(&runtime))
                                .ok()
                                .flatten()
                            else {
                                continue;
                            };
                            if !matches!(usage.state, ProviderAccountUsageState::Available) {
                                continue;
                            }
                            let Some(window) = tightest(Some(&usage)).cloned() else {
                                continue;
                            };
                            rings.push(UsageRing {
                                provider: provider.id.0.clone(),
                                label: provider.label.clone(),
                                account: account.clone(),
                                // The system login is named only beside another account.
                                account_label: several.then(|| label.unwrap_or_default()),
                                window,
                            });
                        }
                    }
                    Some(rings)
                })
                .await;
            let _ = this.update(cx, |sidebar, cx| match rings {
                Some(rings) => {
                    sidebar.usage_rings.answered = true;
                    sidebar.set_usage_rings(rings, cx)
                }
                None => sidebar.usage_rings.read_at_ms = now_ms - REFRESH_MS + RETRY_MS,
            });
        })
        .detach();
    }

    /// Whether a read of the plans has answered since the app opened (until
    /// then they are read in the background too: the desktop may still be
    /// starting).
    pub(super) fn usage_rings_read(&self) -> bool {
        self.usage_rings.answered
    }

    pub fn set_usage_rings(&mut self, rings: Vec<UsageRing>, cx: &mut Context<Self>) {
        self.usage_rings.rings = rings;
        cx.notify();
    }
}

/// What is left, as the ring holds it (an exhausted window holds nothing).
fn left(window: &ProviderUsageWindow) -> f32 {
    if window.is_exhausted {
        0.0
    } else {
        (window.remaining_percent as f32 / 100.0).clamp(0.0, 1.0)
    }
}

/// `railUsageRingTone`: green with more than half left, yellow, orange
/// from a quarter, red from a tenth.
fn ring_color(window: &ProviderUsageWindow) -> Hsla {
    use crate::theme::tailwind::{EMERALD_500, ORANGE_500, RED_500, YELLOW_500};
    let left = left(window) * 100.0;
    if left <= 10.0 {
        RED_500.hsla()
    } else if left <= 25.0 {
        ORANGE_500.hsla()
    } else if left <= 50.0 {
        YELLOW_500.hsla()
    } else {
        EMERALD_500.hsla()
    }
}

/// A circle's arc from twelve o'clock, clockwise, as short segments.
fn paint_arc(bounds: Bounds<Pixels>, fraction: f32, color: Hsla, window: &mut Window) {
    let fraction = fraction.clamp(0.0, 1.0);
    if fraction <= 0.0 {
        return;
    }
    let center = bounds.center();
    let radius = (SIZE - STROKE) / 2.0;
    let steps = (64.0 * fraction).ceil().max(2.0) as usize;
    let at = |step: usize| {
        let angle = -std::f32::consts::FRAC_PI_2
            + std::f32::consts::TAU * fraction * step as f32 / steps as f32;
        point(
            center.x + px(radius * angle.cos()),
            center.y + px(radius * angle.sin()),
        )
    };
    let mut path = gpui::PathBuilder::stroke(px(STROKE));
    path.move_to(at(0));
    for step in 1..=steps {
        path.line_to(at(step));
    }
    if let Ok(path) = path.build() {
        window.paint_path(path, color);
    }
}

fn tip(ring: &UsageRing, cx: &Context<Sidebar>) -> SharedString {
    let window = &ring.window;
    let name: SharedString = match window.window_duration_minutes {
        Some(300) => cx.t("composer.accountUsage.fiveHour"),
        Some(10_080) => cx.t("composer.accountUsage.sevenDay"),
        _ => window.id.replace('_', " ").into(),
    };
    let left = if window.is_exhausted {
        cx.t("composer.accountUsage.limitReached")
    } else {
        cx.t_with(
            "composer.accountUsage.remaining",
            &Args::default().with("percent", window.remaining_percent.round().to_string()),
        )
    };
    let english = cx.global::<I18n>().locale() == Locale::En;
    let reset = window
        .resets_at
        .as_deref()
        .and_then(|at| short_time(at, english))
        .map(|at| {
            format!(
                " · {}",
                cx.t_with(
                    "composer.accountUsage.nextReset",
                    &Args::default().with("date", at)
                )
            )
        })
        .unwrap_or_default();
    let who = match &ring.account_label {
        Some(account) if account.is_empty() => {
            format!("{} · {}", ring.label, cx.t("usageLimit.defaultAccount"))
        }
        Some(account) => format!("{} · {account}", ring.label),
        None => ring.label.clone(),
    };
    format!("{who} · {left} ({name}){reset}").into()
}

fn ring(ring: &UsageRing, cx: &mut Context<Sidebar>) -> AnyElement {
    let track = cx.theme().colors.muted_foreground.opacity(0.22);
    let color = ring_color(&ring.window);
    let left = left(&ring.window);
    let id = format!(
        "rail-usage-{}-{}",
        ring.provider,
        ring.account.as_deref().unwrap_or("default")
    );
    // A second account's mark, so the two rings of one provider part.
    let dot = ring
        .account
        .is_some()
        .then(|| {
            div()
                .absolute()
                .top(px(6.5))
                .right(px(6.0))
                .size(px(5.0))
                .rounded_full()
                .border_1()
                .border_color(cx.theme().colors.sidebar)
                .bg(crate::theme::tailwind::SKY_500.hsla())
        });
    let face = div()
        .id(SharedString::from(id.clone()))
        .debug_selector({
            let id = id.clone();
            move || id.clone()
        })
        .relative()
        .size(px(SIZE))
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .text_color(cx.theme().colors.foreground)
        .cursor_pointer()
        .hover(|style| style.bg(cx.theme().colors.muted.opacity(0.6)))
        .child(
            canvas(
                |_, _, _| {},
                move |bounds, _, window, _| {
                    paint_arc(bounds, 1.0, track, window);
                    paint_arc(bounds, left, color, window);
                },
            )
            .absolute()
            .top_0()
            .left_0()
            .size(px(SIZE)),
        )
        .child(ProviderIcon::new(&ring.provider).size(13.0))
        .children(dot)
        .on_click(cx.listener(|_, _, _, cx| cx.emit(SidebarEvent::OpenUsage)));
    Tooltip::text(SharedString::from(format!("tip-{id}")), face, tip(ring, cx))
        .side(Side::Right)
        .into_any_element()
}

/// The rings, or nothing while no provider has said its plan.
pub(super) fn render(sidebar: &Sidebar, cx: &mut Context<Sidebar>) -> Option<AnyElement> {
    let rings = sidebar.usage_rings.rings.clone();
    if rings.is_empty() {
        return None;
    }
    Some(
        div()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(6.0))
            .mb(px(2.0))
            .children(rings.iter().map(|one| ring(one, cx)))
            .into_any_element(),
    )
}
