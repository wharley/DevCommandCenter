//! `.dcc-composer-surface`: the rounded card on the sidebar color (18px,
//! the surface edge, the card shadow, the calm accent ring while focused)
//! with the prompt field and the toolbar under it.

use gpui::{
    AnyElement, BoxShadow, Context, ExternalPaths, Focusable, FontWeight, SharedString, Window,
    div, point, prelude::*, px,
};

use super::{
    Busy, Composer, context_rail, controls, images, objective, picker, popups, queue, strips,
};
use crate::i18n::Translate;
use crate::project::ProviderIcon;
use crate::theme::ActiveTheme;
use crate::theme::color::mix_oklab;
use crate::ui::{Button, ButtonSize, ButtonVariant, Icon, Tooltip, spinner};

pub(super) fn model_chip(composer: &Composer, cx: &mut Context<Composer>) -> Option<AnyElement> {
    let model_id = composer.selected_model_id()?;
    let provider = composer.selected_provider_id();
    let colors = cx.theme().colors.clone();
    let label = composer
        .model()
        .map(|model| model.label.clone())
        .unwrap_or_else(|| model_id.clone());
    let disabled = composer.turn_settings_disabled();
    let hover = colors.accent.opacity(0.6);
    let trigger = div()
        .flex()
        .h(px(28.0))
        .min_w_0()
        .max_w(px(224.0))
        .items_center()
        .gap(px(6.0))
        .px(px(4.0))
        .py(px(2.0))
        .rounded(px(9.0))
        .text_color(colors.muted_foreground)
        .when(!disabled, |chip| {
            chip.cursor_pointer().hover(move |style| style.bg(hover))
        })
        .when(disabled, |chip| chip.opacity(0.45))
        .children(
            provider
                .as_deref()
                .map(|provider| ProviderIcon::new(provider).size(13.0)),
        )
        .when(composer.fits(super::narrow::MODEL), |chip| {
            chip.child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_size(px(12.0))
                    .line_height(px(16.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(colors.foreground)
                    .child(SharedString::from(picker::compact_model(
                        provider.as_deref(),
                        &label,
                    ))),
            )
        })
        .children(
            composer
                .shown_account_label()
                .filter(|_| composer.fits(super::narrow::EFFORT))
                .map(|account| {
                    div()
                        .flex_shrink_0()
                        .max_w(px(80.0))
                        .truncate()
                        .text_size(px(12.0))
                        .line_height(px(16.0))
                        .text_color(colors.muted_foreground)
                        .child(format!("· {account}"))
                }),
        )
        .when(
            !composer.effort_levels().is_empty() && composer.fits(super::narrow::EFFORT),
            |chip| {
                chip.child(
                    div()
                        .flex_shrink_0()
                        .text_size(px(12.0))
                        .line_height(px(16.0))
                        .text_color(colors.muted_foreground)
                        .child({
                            let id = composer.effort_label_id();
                            let effort = cx.t(&format!("composer.effort.{id}"));
                            // The quick bar sets it apart by its tone alone.
                            if composer.quick || composer.float {
                                effort.to_string()
                            } else {
                                format!("· {effort}")
                            }
                        }),
                )
            },
        )
        .child(
            div()
                .flex_shrink_0()
                .opacity(0.4)
                .child(Icon::new("chevron-down").size(12.0)),
        )
        .into_any_element();
    Some(picker::model_menu(
        composer,
        "model-picker-popover",
        trigger,
        composer.menu_side(),
        cx,
    ))
}

/// While the agent works: stop, and with something written, queue it for
/// later or (when the provider takes it) steer the running turn.
fn running_buttons(composer: &Composer, cx: &mut Context<Composer>) -> AnyElement {
    let stopping = composer.busy == Some(Busy::Stopping);
    let stop = Button::new("composer-stop")
        .variant(ButtonVariant::Destructive)
        .size(ButtonSize::Icon)
        .disabled(stopping)
        .on_click(cx.listener(|composer, _, _, cx| composer.stop(cx)))
        .child(if stopping {
            spinner("composer-stopping", 14.0).into_any_element()
        } else {
            div()
                .size(px(12.0))
                .rounded(px(2.0))
                .bg(cx.theme().colors.destructive)
                .into_any_element()
        });
    let written = !composer.prompt(cx).trim().is_empty();
    let disabled = !composer.can_send(cx);
    let queue =
        written.then(|| {
            let queueing = composer.going_as(Busy::Queueing);
            Tooltip::text(
                "composer-queue-tip",
                Button::new("composer-queue")
                    .variant(ButtonVariant::Outline)
                    .size(ButtonSize::Icon)
                    .disabled(disabled)
                    .on_click(cx.listener(|composer, _, _, cx| {
                        composer.follow_up(queue::FollowUp::Queue, cx)
                    }))
                    .child(if queueing {
                        spinner("composer-queueing", 14.0).into_any_element()
                    } else {
                        Icon::new("list-plus")
                            .size(15.0)
                            .stroke(2.2)
                            .into_any_element()
                    }),
                cx.t("composer.followUp.queue"),
            )
        });
    let steer =
        (written && composer.can_steer()).then(|| {
            let steering = composer.going_as(Busy::Steering);
            Tooltip::text(
                "composer-steer-tip",
                Button::new("composer-steer")
                    .variant(ButtonVariant::Ghost)
                    .size(ButtonSize::Icon)
                    .disabled(disabled)
                    .on_click(cx.listener(|composer, _, _, cx| {
                        composer.follow_up(queue::FollowUp::Steer, cx)
                    }))
                    .child(if steering {
                        spinner("composer-steering", 14.0).into_any_element()
                    } else {
                        Icon::new("corner-up-right")
                            .size(15.0)
                            .stroke(2.1)
                            .into_any_element()
                    }),
                cx.t("composer.followUp.steerNow"),
            )
        });
    div()
        .flex()
        .items_center()
        .gap(px(6.0))
        .child(stop)
        .children(queue)
        .children(steer)
        .into_any_element()
}

fn action_button(composer: &Composer, cx: &mut Context<Composer>) -> AnyElement {
    if composer.session.running {
        return running_buttons(composer, cx);
    }
    let sending = composer.going_as(Busy::Sending);
    Button::new("composer-send")
        .size(ButtonSize::Icon)
        // Waiting for a file: the message is on its way, not off.
        .disabled(!composer.can_send(cx) && !composer.waiting())
        .on_click(cx.listener(|composer, _, window, cx| composer.send(window, cx)))
        .child(if sending {
            spinner("composer-sending", 15.0).into_any_element()
        } else {
            Icon::new("arrow-up")
                .size(15.0)
                .stroke(2.2)
                .into_any_element()
        })
        .into_any_element()
}

pub(super) fn render(
    composer: &mut Composer,
    window: &mut Window,
    cx: &mut Context<Composer>,
) -> AnyElement {
    composer.catch_up_settings();
    if composer.float {
        return super::float_surface::render(composer, cx);
    }
    if composer.quick {
        return super::quick_surface::render(composer, cx);
    }
    let theme = cx.theme();
    let colors = theme.colors.clone();
    let focused = composer
        .input
        .read(cx)
        .focus_handle(cx)
        .contains_focused(window, cx);
    let edge = colors.border.opacity(0.8);
    let border = if focused {
        mix_oklab(colors.accent_calm, 0.45, colors.border)
    } else {
        edge
    };
    let mut shadows = vec![
        BoxShadow {
            color: gpui::black().opacity(0.025),
            offset: point(px(0.0), px(2.0)),
            blur_radius: px(3.0),
            spread_radius: px(0.0),
            inset: false,
        },
        BoxShadow {
            color: gpui::black().opacity(0.04),
            offset: point(px(0.0), px(8.0)),
            blur_radius: px(24.0),
            spread_radius: px(0.0),
            inset: false,
        },
    ];
    if focused {
        shadows.push(BoxShadow {
            color: colors.accent_calm.opacity(0.07),
            offset: point(px(0.0), px(0.0)),
            blur_radius: px(0.0),
            spread_radius: px(3.0),
            inset: false,
        });
    }
    let disabled = !composer.session.usable();
    let voice_active = composer.voice.active();
    let voice_bar = super::voice_view::voice_bar(composer, cx);
    let input = composer.input.clone();
    let density = crate::theme::Density::current(cx);
    let (padding_x, padding_y) = density.composer_padding();
    let drop_border = mix_oklab(colors.accent_calm, 0.7, colors.border);
    let width = composer.width.clone();
    let weak = cx.weak_entity();
    let measure = gpui::canvas(
        move |bounds, _, cx| {
            let now = f32::from(bounds.size.width);
            let before = width.replace(now);
            // A breakpoint crossed: draw the toolbar again for the new width.
            let crossed = [
                super::narrow::PLAN_LABELS,
                super::narrow::EFFORT,
                super::narrow::APPROVAL_LABEL,
                super::narrow::MODEL,
            ]
            .iter()
            .any(|edge| (before > *edge) != (now > *edge));
            if crossed {
                let _ = weak.update(cx, |_, cx| cx.notify());
            }
        },
        |_, _, _, _| {},
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full();
    div()
        .relative()
        .flex_shrink_0()
        .child(measure)
        .px(px(16.0))
        .pb(px(12.0))
        .pt(px(8.0))
        .child(
            div()
                .mx_auto()
                .w_full()
                .max_w(px(crate::screens::conversation::CONTENT_WIDTH))
                .children(super::no_project::context_line(composer, cx))
                .child(
                    div()
                        .id("composer")
                        .relative()
                        // Letting go of a held ⌘⇧D ends push-to-talk.
                        .on_modifiers_changed(cx.listener(|composer, event, window, cx| {
                            composer.dictation_modifiers(event, window, cx)
                        }))
                        .on_drop(cx.listener(
                            |composer,
                             file: &crate::screens::code_column::DraggedFile,
                             window,
                             cx| {
                                composer.mention_file(&file.0, window, cx)
                            },
                        ))
                        .drag_over::<crate::screens::code_column::DraggedFile>(
                            move |style, _, _, _| style.border_color(drop_border),
                        )
                        .on_drop(cx.listener(|composer, paths: &ExternalPaths, _, cx| {
                            composer.add_paths(paths.paths().to_vec(), cx)
                        }))
                        .drag_over::<ExternalPaths>(move |style, _, _, _| {
                            style.border_color(drop_border)
                        })
                        .children(popups::mention_popup(composer, cx))
                        .children(composer.appshots.as_ref().map(|(dialog, _)| dialog.clone()))
                        .children(
                            composer
                                .annotator
                                .as_ref()
                                .map(|(editor, _)| editor.clone()),
                        )
                        .flex()
                        .flex_col()
                        .rounded(px(18.0))
                        .border_1()
                        .border_color(border)
                        .bg(colors.sidebar)
                        .shadow(shadows)
                        .px(px(padding_x))
                        .py(px(padding_y))
                        .when(disabled, |surface| surface.opacity(0.6))
                        .children(super::uploads_view::strip(composer, padding_x, cx))
                        .children(strips::usage_limit_strip(composer, cx))
                        .children(strips::goal_strip(composer, cx))
                        .children(queue::queue_tray(composer, cx))
                        .children(super::issue_strip::issue_strip(composer, cx))
                        .children(super::reply::quote_strip(composer, cx))
                        .children(images::image_strip(composer, cx))
                        .children(super::voice_view::download_strip(composer, cx))
                        .child(
                            div()
                                .id("composer-input")
                                .min_h(px(density.composer_input_min_height()))
                                .text_size(px(14.0))
                                .line_height(px(20.0))
                                .text_color(colors.foreground)
                                .cursor_text()
                                .on_click(move |_, window, cx| {
                                    let handle = input.read(cx).focus_handle(cx);
                                    window.focus(&handle, cx);
                                })
                                .child(composer.input.clone()),
                        )
                        .children(super::uploads_view::waiting_note(composer, cx))
                        // `composer-list-hint`
                        .when(composer.input.read(cx).in_list(), |surface| {
                            surface.child(
                                div()
                                    .debug_selector(|| "composer-list-hint".into())
                                    .mt(px(4.0))
                                    .flex()
                                    .justify_end()
                                    .text_size(px(10.0))
                                    .text_color(colors.muted_foreground)
                                    .child(cx.t("composer.richText.listHint")),
                            )
                        })
                        .child(
                            div()
                                .mt(px(10.0))
                                .flex()
                                .items_end()
                                .justify_between()
                                .gap(px(12.0))
                                .child(
                                    // `min-w-0 overflow-hidden`: what still does not
                                    // fit is cut, never drawn over the chip.
                                    div()
                                        .flex()
                                        .min_w_0()
                                        .overflow_hidden()
                                        .items_center()
                                        .gap(px(6.0))
                                        .child(popups::attach_menu(composer, cx))
                                        .child(controls::approval_menu(composer, cx))
                                        // Dictating, the bar's right side needs the room.
                                        .when(!voice_active, |row| {
                                            row.child(controls::plan_toggle(composer, cx))
                                                .children(objective::objective_control(
                                                    composer, window, cx,
                                                ))
                                                .children(strips::auto_resume_toggle(composer, cx))
                                        }),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_shrink_0()
                                        .items_center()
                                        .gap(px(6.0))
                                        .children(match voice_bar {
                                            Some(bar) => Some(bar),
                                            None => model_chip(composer, cx),
                                        })
                                        .children(super::voice_view::mic_button(composer, cx))
                                        .children(
                                            super::machine_away::away(composer).map(|place| {
                                                super::machine_away::reason(&place, cx)
                                            }),
                                        )
                                        .child(
                                            div().ml(px(6.0)).child(action_button(composer, cx)),
                                        ),
                                ),
                        ),
                )
                .children(context_rail::context_rail(composer, cx)),
        )
        .children(controls::full_access_dialog(composer, cx))
        .into_any_element()
}
