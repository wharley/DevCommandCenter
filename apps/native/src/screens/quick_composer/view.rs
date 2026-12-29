//! How the quick composer looks: one card floating over the other apps,
//! with where the task goes on top, the text in the middle, the composer's
//! bar and the three keys worth knowing. It is as tall as what it holds.

use gpui::{
    AnyElement, BoxShadow, Context, FontWeight, IntoElement, KeyDownEvent, MouseButton, Render,
    SharedString, Window, canvas, div, point, prelude::*, px,
};

use super::QuickComposer;
use crate::app::float_window;
use crate::data::quick_composer::LOCAL;
use crate::i18n::Translate;
use crate::project::ProjectGlyph;
use crate::screens::shell::quick_open::OpenQuickOpen;
use crate::theme::{ActiveTheme, Appearance};
use crate::ui::{Button, ButtonSize, ButtonVariant, Icon, Menu, MenuEntry, MenuItem};

const CARD: f32 = 660.0;
/// The see-through window around the card holds its shadow.
const SIDE: f32 = 48.0;
const TOP: f32 = 32.0;
const BOTTOM: f32 = 68.0;
/// Below the card while a menu is open.
const MENU: f32 = 480.0;

pub const WIDTH: f32 = CARD + 2.0 * SIDE;
/// Before the content is measured.
pub const HEIGHT: f32 = TOP + 184.0 + BOTTOM;

/// `box-shadow: 0 0 0 .5px, 0 18px 50px` of the mockup.
fn shadow(appearance: Appearance) -> Vec<BoxShadow> {
    let (ring, drop) = match appearance {
        Appearance::Light => (gpui::black().opacity(0.16), 0.24),
        Appearance::Dark => (gpui::white().opacity(0.16), 0.6),
    };
    vec![
        BoxShadow {
            color: gpui::black().opacity(drop),
            offset: point(px(0.0), px(18.0)),
            blur_radius: px(50.0),
            spread_radius: px(0.0),
            inset: false,
        },
        BoxShadow {
            color: ring,
            offset: point(px(0.0), px(0.0)),
            blur_radius: px(0.0),
            spread_radius: px(0.5),
            inset: false,
        },
    ]
}

/// A key as the mockup draws it, in the system's own font: Geist has no ⏎.
fn key_cap(key: &'static str, cx: &gpui::App) -> AnyElement {
    let colors = &cx.theme().colors;
    div()
        .rounded(px(5.0))
        .border_1()
        .border_color(colors.border)
        .px(px(5.0))
        .font_family(".SystemUIFont")
        .text_size(px(11.5))
        .line_height(px(16.0))
        .child(key)
        .into_any_element()
}

fn hints(keys: &[(&'static str, &str)], cx: &gpui::App) -> AnyElement {
    let colors = &cx.theme().colors;
    div()
        .debug_selector(|| "quick-hints".into())
        .flex()
        .justify_end()
        .gap(px(16.0))
        .border_t_1()
        .border_color(colors.border)
        .px(px(14.0))
        .py(px(8.0))
        .text_size(px(12.0))
        .line_height(px(17.0))
        .text_color(colors.muted_foreground)
        .children(keys.iter().map(|(key, label)| {
            div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .whitespace_nowrap()
                .child(cx.t(label))
                .child(key_cap(key, cx))
        }))
        .into_any_element()
}

impl QuickComposer {
    fn chip(&self, id: &'static str, cx: &Context<Self>) -> gpui::Stateful<gpui::Div> {
        let colors = &cx.theme().colors;
        let hover = colors.muted;
        div()
            .id(id)
            .debug_selector(move || id.into())
            .flex()
            .h(px(28.0))
            .items_center()
            .gap(px(6.0))
            .px(px(8.0))
            .rounded(px(9.0))
            .text_size(px(12.5))
            .line_height(px(18.0))
            .font_weight(FontWeight::MEDIUM)
            .whitespace_nowrap()
            .text_color(colors.muted_foreground)
            .when(!self.locked(), |chip| {
                chip.cursor_pointer().hover(move |chip| chip.bg(hover))
            })
            // The line around the chips drags the window.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
    }

    fn project_chip(&self, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors.clone();
        let project = self.project();
        let name = project
            .as_ref()
            .map(|project| SharedString::from(project.display_name.clone()))
            .unwrap_or_else(|| cx.t("quickComposer.selectProject"));
        self.chip("quick-project", cx)
            .min_w_0()
            .text_color(colors.foreground)
            .when(self.chooser.is_some(), |chip| chip.bg(colors.muted))
            .on_click(cx.listener(|quick, _, window, cx| quick.toggle_chooser(window, cx)))
            .children(project.map(|project| {
                ProjectGlyph::new(
                    project.icon.as_deref(),
                    project.color.as_deref(),
                    Some(project.root_path.as_str()),
                )
                .tile(18.0)
                .radius(px(5.0))
            }))
            .child(div().min_w_0().truncate().child(name))
            .child(chevron())
            .into_any_element()
    }

    /// Where it runs, once there is another computer to say it of.
    fn place_chip(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.machines.is_empty() && self.selection.machine.is_none() {
            return None;
        }
        let icon = match &self.selection.machine {
            None => "laptop",
            Some(_) if self.away() => "server-off",
            Some(_) => "server",
        };
        Some(
            self.chip("quick-computer", cx)
                .flex_shrink_0()
                .max_w(px(190.0))
                .on_click(cx.listener(|quick, _, window, cx| quick.toggle_chooser(window, cx)))
                .child(Icon::new(icon).size(14.0).stroke(1.8))
                .child(div().min_w_0().truncate().child(self.place_name(cx)))
                .child(chevron())
                .into_any_element(),
        )
    }

    fn mode_chip(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.project()?;
        let local = self.selection.mode() == LOCAL;
        let (icon, label) = if local {
            ("folder", "quickComposer.direct")
        } else {
            ("git-branch", "newTask.execution.worktree")
        };
        let chip = self
            .chip("quick-mode", cx)
            .flex_shrink_0()
            .child(Icon::new(icon).size(14.0).stroke(1.8))
            .child(cx.t(label));
        if self.locked() || self.selection.clones() {
            return Some(chip.into_any_element());
        }
        let chip = chip.child(chevron());
        let entries = [
            (
                false,
                "git-branch",
                cx.t("newTask.execution.worktree"),
                cx.t("newTask.execution.protectedDescription"),
            ),
            (
                true,
                "folder",
                cx.t("quickComposer.direct"),
                cx.t("newTask.execution.localDescription"),
            ),
        ];
        let (this, opened) = (cx.entity().downgrade(), cx.entity().downgrade());
        let menu = Menu::dropdown(
            "quick-mode-menu",
            move |_| chip.into_any_element(),
            move |_, _| {
                entries
                    .iter()
                    .map(|(as_local, icon, label, detail)| {
                        let (this, as_local) = (this.clone(), *as_local);
                        let item = MenuItem::new(label.clone(), move |_, cx| {
                            let _ = this.update(cx, |quick, cx| quick.set_mode(as_local, cx));
                        })
                        .icon(Icon::new(icon).size(14.0))
                        .detail(detail.clone());
                        MenuEntry::Item(if as_local == local {
                            item.trailing("✓")
                        } else {
                            item
                        })
                    })
                    .collect()
            },
        )
        .on_open_change(move |open, _, cx| {
            let _ = opened.update(cx, |quick, cx| {
                quick.mode_open = open;
                cx.notify();
            });
        });
        Some(div().flex_shrink_0().child(menu).into_any_element())
    }

    fn destination_line(&self, cx: &mut Context<Self>) -> AnyElement {
        let muted = cx.theme().colors.muted_foreground;
        let linked = self.linked_count();
        // The open panel has them as an option.
        let with_folders = linked > 0 && self.selection.includes_linked() && self.chooser.is_none();
        div()
            .id("quick-destination")
            .flex()
            .items_center()
            .gap(px(2.0))
            .px(px(12.0))
            .pt(px(10.0))
            .on_mouse_down(MouseButton::Left, |_, window, _| window.start_window_move())
            .child(self.project_chip(cx))
            .children(self.place_chip(cx))
            .children(self.mode_chip(cx))
            .when(with_folders, |line| {
                line.child(
                    self.chip("quick-folders", cx)
                        .flex_shrink_0()
                        .on_click(
                            cx.listener(|quick, _, window, cx| quick.toggle_chooser(window, cx)),
                        )
                        .child(Icon::new("folder-plus").size(14.0).stroke(1.8))
                        .child(format!("+{linked}")),
                )
            })
            .child(div().flex_1())
            .child(
                div()
                    .flex_shrink_0()
                    .debug_selector(|| "quick-close".into())
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        Button::new("quick-close")
                            .variant(ButtonVariant::Ghost)
                            .size(ButtonSize::IconSm)
                            .text_color(muted)
                            .on_click(cx.listener(|quick, _, _, cx| quick.close(cx)))
                            .child(Icon::new("x").size(14.0)),
                    ),
            )
            .into_any_element()
    }

    /// Measures the card and gives the window its height: the card's and
    /// its shadow's, or room for the menu that is open.
    fn measure(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let menu = self.mode_open || self.composer.read(cx).menu_open();
        let fitted = self.fitted.clone();
        canvas(
            move |bounds, window, cx| {
                let below = if menu { MENU } else { BOTTOM };
                let height = (TOP + f32::from(bounds.size.height) + below).ceil();
                if fitted.replace(height) != height {
                    float_window::fit(window, WIDTH, height, cx);
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_full()
    }
}

fn chevron() -> AnyElement {
    div()
        .flex_shrink_0()
        .opacity(0.55)
        .child(Icon::new("chevron-down").size(12.0))
        .into_any_element()
}

impl Render for QuickComposer {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let held = self.held(cx);
        self.composer
            .update(cx, |composer, _| composer.quick_held = held);
        let theme = cx.theme();
        let (colors, appearance) = (theme.colors.clone(), theme.appearance);
        let notice = self.notice(cx);
        let choosing = self.chooser.is_some();
        let foot = if notice.is_some() {
            None
        } else if choosing {
            let computers =
                (!self.machines.is_empty()).then_some(("⇥", "quickComposer.keys.computer"));
            let keys: Vec<_> = computers
                .into_iter()
                .chain([
                    ("↑↓", "quickComposer.keys.move"),
                    ("⏎", "quickComposer.keys.pick"),
                ])
                .collect();
            Some(hints(&keys, cx))
        } else {
            Some(hints(
                &[
                    ("⌘P", "quickComposer.keys.where"),
                    ("esc", "quickComposer.keys.keep"),
                    ("⏎", "quickComposer.keys.send"),
                ],
                cx,
            ))
        };
        let card = div()
            .debug_selector(|| "quick-card".into())
            .relative()
            .flex_shrink_0()
            .w(px(CARD))
            .rounded(px(18.0))
            .bg(colors.background)
            .text_color(colors.foreground)
            .shadow(shadow(appearance))
            .child(self.measure(cx))
            .child(self.destination_line(cx))
            .children(notice)
            .map(|card| match self.chooser_panel(cx) {
                Some(panel) => card.child(panel),
                None => card.child(self.composer.clone()),
            })
            .children(foot);
        div()
            .id("quick-composer")
            .debug_selector(|| "quick-composer".into())
            .track_focus(&self.focus)
            // Ahead of the fields, which take Esc for themselves.
            .capture_action(
                cx.listener(|quick, _: &crate::ui::text_area::Cancel, window, cx| {
                    cx.stop_propagation();
                    quick.escape(window, cx);
                }),
            )
            .capture_action(
                cx.listener(|quick, _: &crate::ui::text_input::Cancel, window, cx| {
                    cx.stop_propagation();
                    quick.escape(window, cx);
                }),
            )
            .on_action(
                cx.listener(|quick, _: &OpenQuickOpen, window, cx| {
                    quick.toggle_chooser(window, cx)
                }),
            )
            .on_key_down(cx.listener(|quick, event: &KeyDownEvent, window, cx| {
                let key = &event.keystroke;
                if key.key == "escape" {
                    quick.escape(window, cx);
                } else if key.key == "p" && key.modifiers.platform && !key.modifiers.shift {
                    quick.toggle_chooser(window, cx);
                }
            }))
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .pt(px(TOP))
            .child(card)
    }
}
