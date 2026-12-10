//! The simulator as a small picture in a corner of the conversation, for
//! watching an agent use it without the Device panel open: the screen, what
//! the agent just did under it, and the panel one click away. It shows only
//! the task on screen's own simulator. Closing it leaves the simulator (and
//! the agent) running; the agent's next `dcc_device_open` brings it back.
//! It is dragged by its bar to another corner, which is remembered.

use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use dcc_server::device_tools::DeviceAction;
use gpui::{
    AnyElement, BoxShadow, Bounds, Context, DragMoveEvent, EmptyView, FontWeight, MouseButton,
    MouseDownEvent, MouseUpEvent, Pixels, SharedString, canvas, div, point, prelude::*, px,
    surface,
};

use super::view::{CORNER, corner_mask};
use super::{DeviceEvent, DevicePanel, Phase};
use crate::i18n::{Args, Translate};
use crate::prefs::PreviewCorner;
use crate::theme::ActiveTheme;
use crate::theme::fonts;
use crate::ui::{Button, ButtonSize, ButtonVariant, Icon, Tooltip};

/// The screen's width in the picture.
const SCREEN_WIDTH: f32 = 180.0;
const PAD: f32 = 8.0;
/// Room from the conversation's sides and top.
pub const EDGE: f32 = 16.0;
pub const TOP: f32 = 64.0;
/// Above the composer.
const BOTTOM: f32 = 150.0;
/// In a wide window the details card's lane runs beside the composer: the
/// picture sits low in it, under the card.
const LANE_BOTTOM: f32 = 24.0;
/// How long a tap's ring stays on the screen.
const RING: Duration = Duration::from_millis(900);
/// A shorter move is a click on the bar, not a drag.
const DRAG_MIN: f32 = 6.0;

/// Where the simulator shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Presentation {
    /// The Device panel beside the conversation.
    #[default]
    Docked,
    /// The picture in the corner.
    Floating,
    /// A pill in the corner.
    Collapsed,
    /// Closed by the person; the simulator keeps running.
    Hidden,
}

/// The agent's last step on the simulator shown.
pub(crate) struct Step {
    pub action: DeviceAction,
    pub at: Instant,
}

/// A drag of the picture by its bar.
#[derive(Clone, Copy)]
pub(crate) struct Drag {
    pointer: (f32, f32),
    offset: (f32, f32),
}

/// The drag payload, so only the picture's own listener sees it.
#[derive(Clone)]
pub struct PreviewGrip;

/// How far from the conversation's bottom the picture sits, in an area
/// `width` wide.
pub(crate) fn bottom(width: f32) -> f32 {
    if crate::screens::conversation::details_card::fits(width) {
        LANE_BOTTOM
    } else {
        BOTTOM
    }
}

/// The corner nearest to `center` in an area of `size`.
pub(crate) fn nearest(center: (f32, f32), size: (f32, f32)) -> PreviewCorner {
    match (center.1 < size.1 / 2.0, center.0 < size.0 / 2.0) {
        (true, true) => PreviewCorner::TopLeft,
        (true, false) => PreviewCorner::TopRight,
        (false, true) => PreviewCorner::BottomLeft,
        (false, false) => PreviewCorner::BottomRight,
    }
}

/// What the agent did, in the person's words.
pub(crate) fn caption(action: &DeviceAction, cx: &gpui::App) -> SharedString {
    let with = |key: &str, name: &'static str, value: String| {
        cx.t_with(key, &Args::default().with(name, value))
    };
    match action {
        DeviceAction::Look => cx.t("device.preview.looked"),
        DeviceAction::Tap {
            label: Some(label), ..
        } => with("device.preview.tappedOn", "label", label.clone()),
        DeviceAction::Tap { .. } => cx.t("device.preview.tapped"),
        DeviceAction::Swipe => cx.t("device.preview.swiped"),
        DeviceAction::Type(text) => {
            let line = text.lines().next().unwrap_or_default();
            let mut short: String = line.chars().take(24).collect();
            if short.chars().count() < text.chars().count() {
                short.push('…');
            }
            with("device.preview.typed", "text", short)
        }
        DeviceAction::Button(name) => {
            let button = match name.as_str() {
                "home" => cx.t("device.home").to_string(),
                "lock" => cx.t("device.lock").to_string(),
                "app_switcher" => cx.t("device.switcher").to_string(),
                other => other.to_string(),
            };
            with("device.preview.pressed", "button", button)
        }
        DeviceAction::Launch(app) => with("device.preview.launched", "app", app.clone()),
        DeviceAction::OpenUrl(url) => with("device.preview.opened", "url", url.clone()),
        DeviceAction::Install => cx.t("device.preview.installed"),
    }
}

impl DevicePanel {
    pub(crate) fn set_presentation(&mut self, presentation: Presentation, cx: &mut Context<Self>) {
        if self.presentation == presentation {
            return;
        }
        self.presentation = presentation;
        self.drag = None;
        cx.emit(DeviceEvent::Presentation);
        cx.notify();
    }

    /// The picture shows the task on screen's own simulator, nothing else.
    pub(crate) fn preview_shown(&self) -> bool {
        let own = self
            .task
            .as_ref()
            .and_then(|task| self.owners.of_task(&task.task_id));
        matches!(
            self.presentation,
            Presentation::Floating | Presentation::Collapsed
        ) && self.phase != Phase::Choosing
            && own.is_some()
            && own == self.current.as_ref().map(|sim| sim.udid.as_str())
    }

    /// An agent's step on `udid`: the caption, and a ring where it tapped.
    pub(crate) fn agent_did(&mut self, udid: &str, action: DeviceAction, cx: &mut Context<Self>) {
        if self.current.as_ref().is_none_or(|sim| sim.udid != udid) {
            return;
        }
        let tapped = matches!(action, DeviceAction::Tap { .. });
        self.step = Some(Step {
            action,
            at: Instant::now(),
        });
        if tapped {
            self._ring = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(RING).await;
                let _ = this.update(cx, |_, cx| cx.notify());
            }));
        }
        cx.notify();
    }

    fn start_drag(&mut self, event: &MouseDownEvent) {
        let pointer = (f32::from(event.position.x), f32::from(event.position.y));
        self.drag = Some(Drag {
            pointer,
            offset: (0.0, 0.0),
        });
    }

    fn follow_drag(&mut self, position: gpui::Point<Pixels>) -> bool {
        let Some(drag) = self.drag.as_mut() else {
            return false;
        };
        drag.offset = (
            f32::from(position.x) - drag.pointer.0,
            f32::from(position.y) - drag.pointer.1,
        );
        true
    }

    /// The drag ends: the picture goes to the corner nearest to where it
    /// was let go.
    fn finish_drag(&mut self, cx: &mut Context<Self>) {
        let Some(drag) = self.drag.take() else {
            return;
        };
        let (dx, dy) = drag.offset;
        if dx.hypot(dy) < DRAG_MIN {
            cx.notify();
            return;
        }
        // Where it was last drawn, the drag's offset already in.
        let card = self.card.get();
        let area = self.area.get();
        let center = (
            f32::from(card.center().x - area.origin.x),
            f32::from(card.center().y - area.origin.y),
        );
        let size = (f32::from(area.size.width), f32::from(area.size.height));
        let corner = nearest(center, size);
        if corner != self.corner {
            self.corner = corner;
            cx.emit(DeviceEvent::Moved(corner));
        }
        cx.notify();
    }

    fn status(&self, cx: &Context<Self>) -> (SharedString, gpui::Hsla) {
        let colors = &cx.theme().colors;
        match (&self.phase, self.picture.is_some()) {
            (Phase::Live, true) => (cx.t("device.preview.live"), colors.success),
            (Phase::Failed(_), _) => (cx.t("device.preview.failed"), colors.destructive),
            _ => (cx.t("device.preview.starting"), colors.warning),
        }
    }

    fn preview_button(
        id: &'static str,
        icon: &'static str,
        label: SharedString,
        cx: &mut Context<Self>,
        then: impl Fn(&mut Self, &mut Context<Self>) + 'static,
    ) -> AnyElement {
        Tooltip::text(
            id,
            Button::new(id)
                .variant(ButtonVariant::Ghost)
                .size(ButtonSize::IconSm)
                .muted()
                .child(Icon::new(icon).size(13.0))
                .on_click(cx.listener(move |panel, _, _, cx| then(panel, cx))),
            label,
        )
        .into_any_element()
    }

    /// The dot says live, starting or failed; the screen says the rest.
    fn preview_bar(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let (_, dot) = self.status(cx);
        let name = self
            .current
            .as_ref()
            .map(|sim| sim.name.clone())
            .unwrap_or_default();
        let collapse = cx.t("device.preview.collapse");
        let dock = cx.t("device.preview.dock");
        let hide = cx.t("device.preview.hide");
        div()
            .id("device-preview-bar")
            .debug_selector(|| "device-preview-bar".into())
            .flex()
            .items_center()
            .gap(px(6.0))
            .h(px(30.0))
            .pl(px(4.0))
            .cursor_grab()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|panel, event: &MouseDownEvent, _, _| panel.start_drag(event)),
            )
            .on_drag(PreviewGrip, |_, _, _, cx| cx.new(|_| EmptyView))
            .child(div().size(px(7.0)).flex_shrink_0().rounded_full().bg(dot))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_baseline()
                    .gap(px(6.0))
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_size(px(12.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(name),
                    ),
            )
            .child(Self::preview_button(
                "device-preview-collapse",
                "minus",
                collapse,
                cx,
                |panel, cx| panel.set_presentation(Presentation::Collapsed, cx),
            ))
            .child(Self::preview_button(
                "device-preview-dock",
                "maximize-2",
                dock,
                cx,
                |panel, cx| panel.set_presentation(Presentation::Docked, cx),
            ))
            .child(Self::preview_button(
                "device-preview-hide",
                "x",
                hide,
                cx,
                |panel, cx| panel.set_presentation(Presentation::Hidden, cx),
            ))
            .into_any_element()
    }

    fn preview_screen(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors.clone();
        let (width, height) = match self.size {
            (0, _) | (_, 0) => (1179.0, 2556.0),
            (width, height) => (width as f32, height as f32),
        };
        let screen_height = SCREEN_WIDTH * height / width;
        let ring = self.step.as_ref().and_then(|step| match step.action {
            DeviceAction::Tap { x, y, .. } if step.at.elapsed() < RING => Some((x as f32, y as f32)),
            _ => None,
        });
        let overlay = match (&self.phase, self.picture.is_some()) {
            (Phase::Live, true) => None,
            (Phase::Failed(reason), _) => {
                let retry = self.current.clone();
                Some(
                    div()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(px(10.0))
                        .px(px(16.0))
                        .text_center()
                        .child(Icon::new("circle-alert").size(20.0).color(colors.destructive))
                        .child(SharedString::from(reason.clone()))
                        .when_some(retry, |column, sim| {
                            column.child(
                                Button::new("device-preview-retry")
                                    .variant(ButtonVariant::Outline)
                                    .size(ButtonSize::Sm)
                                    .on_click(cx.listener(move |panel, _, _, cx| {
                                        cx.stop_propagation();
                                        panel.open(sim.clone(), cx)
                                    }))
                                    .child(cx.t("device.retry")),
                            )
                        })
                        .into_any_element(),
                )
            }
            _ => {
                let name = self
                    .current
                    .as_ref()
                    .map(|sim| sim.name.clone())
                    .unwrap_or_default();
                Some(
                    div()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(px(10.0))
                        .px(px(16.0))
                        .text_center()
                        .child(crate::ui::spinner("device-preview-busy", 18.0))
                        .child(cx.t_with("device.starting", &Args::default().with("name", name)))
                        .into_any_element(),
                )
            }
        };
        div()
            .id("device-preview-screen")
            .debug_selector(|| "device-preview-screen".into())
            .relative()
            .w(px(SCREEN_WIDTH))
            .h(px(screen_height))
            .bg(gpui::black())
            .cursor_pointer()
            .on_click(cx.listener(|panel, _, _, cx| {
                panel.set_presentation(Presentation::Docked, cx)
            }))
            .children(self.picture.clone().map(|picture| surface(picture).size_full()))
            .when_some(overlay, |screen, overlay| {
                screen.child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(11.0))
                        .text_color(gpui::white().opacity(0.85))
                        .child(overlay),
                )
            })
            .when_some(ring, |screen, (x, y)| {
                screen.child(
                    div()
                        .absolute()
                        .left(px(x * SCREEN_WIDTH - 12.0))
                        .top(px(y * screen_height - 12.0))
                        .size(px(24.0))
                        .rounded_full()
                        .border_2()
                        .border_color(gpui::white().opacity(0.9))
                        .bg(gpui::white().opacity(0.28)),
                )
            })
            .child(corner_mask(
                SCREEN_WIDTH * CORNER,
                colors.card,
                colors.border,
            ))
            .into_any_element()
    }

    fn preview_caption(&self, cx: &Context<Self>) -> AnyElement {
        let colors = &cx.theme().colors;
        let text = match &self.step {
            Some(step) => caption(&step.action, cx),
            None => self
                .current
                .as_ref()
                .map(|sim| SharedString::from(sim.runtime.clone()))
                .unwrap_or_default(),
        };
        div()
            .debug_selector(|| "device-preview-caption".into())
            .mt(px(8.0))
            .px(px(4.0))
            .h(px(16.0))
            .truncate()
            .font_family(fonts::MONO)
            .text_size(px(10.5))
            .text_color(colors.muted_foreground)
            .child(text)
            .into_any_element()
    }

    fn shadow(cx: &Context<Self>) -> Vec<BoxShadow> {
        let dark = cx.theme().appearance == crate::theme::Appearance::Dark;
        vec![BoxShadow {
            color: gpui::black().opacity(if dark { 0.5 } else { 0.14 }),
            offset: point(px(0.0), px(10.0)),
            blur_radius: px(28.0),
            spread_radius: px(0.0),
            inset: false,
        }]
    }

    fn preview_pill(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors.clone();
        let (status, dot) = self.status(cx);
        let name = self
            .current
            .as_ref()
            .map(|sim| sim.name.clone())
            .unwrap_or_default();
        div()
            .id("device-preview-pill")
            .debug_selector(|| "device-preview-pill".into())
            .flex()
            .items_center()
            .gap(px(8.0))
            .h(px(34.0))
            .pl(px(10.0))
            .pr(px(12.0))
            .rounded_full()
            .border_1()
            .border_color(colors.border)
            .bg(colors.card)
            .shadow(Self::shadow(cx))
            .cursor_pointer()
            .text_size(px(12.0))
            .on_click(cx.listener(|panel, _, _, cx| {
                panel.set_presentation(Presentation::Floating, cx)
            }))
            .child(Icon::new("smartphone").size(14.0))
            .child(div().font_weight(FontWeight::SEMIBOLD).child(name))
            .child(div().size(px(7.0)).rounded_full().bg(dot))
            .child(div().text_color(colors.muted_foreground).child(status))
            .into_any_element()
    }

    /// The picture (or the pill) where the shell places it.
    pub(crate) fn render_preview(&mut self, cx: &mut Context<Self>) -> AnyElement {
        if !self.preview_shown() {
            return div().into_any_element();
        }
        if self.presentation == Presentation::Collapsed {
            return self.preview_pill(cx);
        }
        let colors = cx.theme().colors.clone();
        let (dx, dy) = self.drag.map(|drag| drag.offset).unwrap_or_default();
        let card = self.card.clone();
        div()
            .id("device-preview")
            .debug_selector(|| "device-preview".into())
            .relative()
            .left(px(dx))
            .top(px(dy))
            .w(px(SCREEN_WIDTH + 2.0 * PAD))
            .px(px(PAD))
            .pt(px(4.0))
            .pb(px(6.0))
            .rounded(px(16.0))
            .border_1()
            .border_color(colors.border)
            .bg(colors.card)
            .text_color(colors.card_foreground)
            .shadow(Self::shadow(cx))
            .occlude()
            .on_drag_move(cx.listener(
                |panel, event: &DragMoveEvent<PreviewGrip>, _, cx| {
                    if panel.follow_drag(event.event.position) {
                        cx.notify();
                    }
                },
            ))
            .capture_any_mouse_up(cx.listener(|panel, _: &MouseUpEvent, _, cx| {
                panel.finish_drag(cx)
            }))
            .child(self.preview_bar(cx))
            .child(self.preview_screen(cx))
            .child(self.preview_caption(cx))
            .child(
                canvas(
                    move |bounds: Bounds<Pixels>, _, _| card.set(bounds),
                    |_, _, _, _| {},
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            )
            .into_any_element()
    }
}

/// Where the shell measures the conversation, for the drag's corner.
pub(crate) type Area = Rc<Cell<Bounds<Pixels>>>;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::screens::device::tests::{draw, first_picture, open, sim, task};
    use gpui::TestAppContext;

    /// The picture shows the task on screen's own simulator only, and
    /// says what the agent did on it.
    #[gpui::test]
    fn the_picture_shows_only_the_tasks_own_simulator(cx: &mut TestAppContext) {
        let (panel, cx) = open(cx);
        panel.update(cx, |panel, cx| {
            panel.presentation = Presentation::Floating;
            panel.simulators = vec![sim("A", true)];
            panel.task_changed(Some(task("1")), &[], cx);
            panel.phase = Phase::Live;
            panel.size = (1206, 2622);
            panel.picture = Some(first_picture());
            panel.agent_did(
                "A",
                DeviceAction::Tap {
                    label: Some("Entrar".into()),
                    x: 0.5,
                    y: 0.6,
                },
                cx,
            );
            // Another simulator's step is not this one's.
            panel.agent_did("B", DeviceAction::Install, cx);
            cx.notify();
        });
        draw(cx);
        assert!(cx.debug_bounds("device-preview").is_some());
        assert!(cx.debug_bounds("device-panel").is_none(), "not docked");
        let caption = panel.update(cx, |panel, cx| {
            caption(&panel.step.as_ref().unwrap().action, cx)
        });
        assert_eq!(caption.as_ref(), "tocou em “Entrar”");

        // Collapsed: the pill; hidden: nothing, the simulator still shown.
        panel.update(cx, |panel, cx| {
            panel.set_presentation(Presentation::Collapsed, cx)
        });
        draw(cx);
        assert!(cx.debug_bounds("device-preview-pill").is_some());
        assert!(cx.debug_bounds("device-preview").is_none());
        panel.update(cx, |panel, cx| panel.set_presentation(Presentation::Hidden, cx));
        draw(cx);
        assert!(cx.debug_bounds("device-preview-pill").is_none());
        assert!(panel.read_with(cx, |panel, _| panel.current.is_some()));

        // A task without its own simulator: nothing in the corner.
        panel.update(cx, |panel, cx| {
            panel.set_presentation(Presentation::Floating, cx);
            panel.owners.release_task("1");
            cx.notify();
        });
        draw(cx);
        assert!(cx.debug_bounds("device-preview").is_none());
    }

    #[gpui::test]
    fn the_caption_says_each_step(cx: &mut TestAppContext) {
        cx.update(|cx| {
            crate::i18n::I18n::init(crate::i18n::Locale::PtBr, cx);
            let said = |action| caption(&action, cx).to_string();
            assert_eq!(said(DeviceAction::Look), "olhou a tela");
            assert_eq!(
                said(DeviceAction::Tap {
                    label: None,
                    x: 0.1,
                    y: 0.1
                }),
                "tocou na tela"
            );
            assert_eq!(
                said(DeviceAction::Type("teste@loja.dev".into())),
                "digitou “teste@loja.dev”"
            );
            assert_eq!(
                said(DeviceAction::Type("uma frase bem longa para caber".into())),
                "digitou “uma frase bem longa para…”"
            );
            assert_eq!(said(DeviceAction::Button("home".into())), "apertou Início");
        });
    }

    /// The picture over a plain background, light and dark, as PNGs in
    /// `DCC_DEVICE_PREVIEW_DIR`.
    #[test]
    #[ignore = "renders with the GPU"]
    fn device_preview_picture() {
        use crate::data::device::Simulator;
        use crate::theme::{Theme, ThemePreference};
        use gpui::{AppContext, WindowAppearance, size};
        use std::sync::Arc;

        let out = std::env::var("DCC_DEVICE_PREVIEW_DIR").expect("DCC_DEVICE_PREVIEW_DIR");
        for (name, preference, appearance) in [
            ("light", ThemePreference::Light, WindowAppearance::Light),
            ("dark", ThemePreference::Dark, WindowAppearance::Dark),
        ] {
            let mut cx = gpui::HeadlessAppContext::with_platform(
                Arc::new(gpui_apple::AppleTextSystem::new()),
                Arc::new(crate::assets::Assets),
                gpui_platform::current_headless_renderer,
            );
            cx.update(|cx| {
                cx.set_global(Theme::new(preference, appearance));
                crate::i18n::I18n::init(crate::i18n::Locale::PtBr, cx);
            });
            let window = cx
                .open_window(size(px(260.0), px(520.0)), |_, cx| {
                    let panel = cx.new(|cx| {
                        let mut panel = DevicePanel::new(cx);
                        panel.presentation = Presentation::Floating;
                        panel.task = Some(task("1"));
                        panel.owners.claim("A", task("1"));
                        panel.current = Some(Simulator {
                            name: "iPhone 17".into(),
                            ..sim("A", true)
                        });
                        panel.phase = Phase::Live;
                        panel.size = (1206, 2622);
                        panel.picture = Some(first_picture());
                        panel.step = Some(Step {
                            action: DeviceAction::Tap {
                                label: Some("Ajustes".into()),
                                x: 0.5,
                                y: 0.5,
                            },
                            at: Instant::now(),
                        });
                        panel
                    });
                    cx.new(|_| Backdrop(panel))
                })
                .unwrap();
            cx.update_window(window.into(), |_, window, _| window.refresh())
                .unwrap();
            cx.run_until_parked();
            let image = cx.capture_screenshot(window.into()).unwrap();
            image.save(format!("{out}/device-preview-{name}.png")).unwrap();
        }
    }

    /// The conversation's background behind the picture.
    struct Backdrop(gpui::Entity<DevicePanel>);

    impl gpui::Render for Backdrop {
        fn render(&mut self, _: &mut gpui::Window, cx: &mut Context<Self>) -> impl IntoElement {
            div()
                .size_full()
                .bg(cx.theme().colors.background)
                .p(px(24.0))
                .child(self.0.clone())
        }
    }

    #[test]
    fn a_drop_goes_to_the_nearest_corner() {
        let size = (1000.0, 800.0);
        assert_eq!(nearest((100.0, 100.0), size), PreviewCorner::TopLeft);
        assert_eq!(nearest((900.0, 100.0), size), PreviewCorner::TopRight);
        assert_eq!(nearest((100.0, 700.0), size), PreviewCorner::BottomLeft);
        assert_eq!(nearest((900.0, 700.0), size), PreviewCorner::BottomRight);
    }
}
