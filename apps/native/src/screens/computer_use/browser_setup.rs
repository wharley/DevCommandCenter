//! "<Browser>: agir na página por trás", inside "Permitir Computer Use?":
//! for each chosen Chromium browser, whether its remote debugging is on
//! (read again with the card's status, every 1.5s), and how the person
//! turns it on once: paste `chrome://inspect/#remote-debugging` into a new
//! tab and tick the box. The browser does not open that page for other
//! apps, so the button copies it and brings the browser forward. On macOS
//! some browsers' profile folders need Full Disk Access first.

use gpui::{AnyElement, ClipboardItem, Context, FontWeight, SharedString, div, prelude::*, px};

use super::approval::ComputerApprovals;
use crate::data::computer_use::{BrowserDebugging, DebuggingState};
use crate::i18n::{Args, Translate};
use crate::theme::ActiveTheme;
use crate::ui::{Button, ButtonSize, ButtonVariant, Icon, Toaster};

const FULL_DISK_ACCESS: &str =
    "x-apple.systempreferences:com.apple.preference.security?Privacy_AllFiles";

fn small(text: impl Into<SharedString>) -> gpui::Div {
    div()
        .text_size(px(12.0))
        .line_height(px(16.0))
        .child(text.into())
}

impl ComputerApprovals {
    /// One section per chosen browser, in the order chosen.
    pub(super) fn browser_setup(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(status) = self.status.as_ref() else {
            return Vec::new();
        };
        let browsers: Vec<BrowserDebugging> = self
            .chosen_apps()
            .iter()
            .filter_map(|id| status.browsers.iter().find(|b| &b.bundle_id == id).cloned())
            .collect();
        browsers
            .into_iter()
            .enumerate()
            .map(|(index, browser)| self.browser_section(index, browser, cx))
            .collect()
    }

    fn browser_section(
        &self,
        index: usize,
        browser: BrowserDebugging,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = cx.theme().colors.clone();
        let muted = colors.muted_foreground;
        let name = Args::default().with("browser", browser.browser.clone());
        let on = browser.state == DebuggingState::On;
        let chip = div()
            .flex()
            .items_center()
            .gap(px(5.0))
            .flex_none()
            .rounded_full()
            .px(px(8.0))
            .py(px(2.0))
            .text_size(px(12.0))
            .line_height(px(16.0))
            .bg(if on {
                colors.success.opacity(0.16)
            } else {
                colors.muted
            })
            .text_color(if on {
                colors.success_foreground
            } else {
                muted
            })
            .child(
                div()
                    .size(px(6.0))
                    .rounded_full()
                    .bg(if on { colors.success } else { muted.opacity(0.6) }),
            )
            .child(cx.t(if on {
                "settings.computerUse.approval.browser.on"
            } else {
                "settings.computerUse.approval.browser.off"
            }));
        let title = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .child(
                div()
                    .min_w_0()
                    .font_weight(FontWeight::MEDIUM)
                    .child(cx.t_with("settings.computerUse.approval.browser.title", &name)),
            )
            .child(chip);
        let strong = |text: SharedString| {
            div()
                .font_weight(FontWeight::MEDIUM)
                .text_color(colors.foreground)
                .child(text)
        };
        let consent_note = div()
            .flex()
            .flex_wrap()
            .gap_x(px(4.0))
            .child(cx.t_with("settings.computerUse.approval.browser.consentBefore", &name))
            .child(strong("Allow remote debugging?".into()))
            .child(cx.t("settings.computerUse.approval.browser.consentAfter"));
        let body: Vec<AnyElement> = match browser.state {
            DebuggingState::On => vec![
                small(cx.t_with("settings.computerUse.approval.browser.ready", &name))
                    .text_color(muted)
                    .into_any_element(),
                small("")
                    .text_color(muted)
                    .flex()
                    .gap(px(6.0))
                    .child(Icon::new("circle-alert").size(14.0))
                    .child(consent_note)
                    .into_any_element(),
            ],
            DebuggingState::NoAccess => {
                let open = Button::new(("computer-browser-fda", index))
                    .variant(ButtonVariant::Outline)
                    .size(ButtonSize::Sm)
                    .on_click(cx.listener(|_, _, _, cx| cx.open_url(FULL_DISK_ACCESS)))
                    .child(cx.t("settings.computerUse.approval.browser.openFullDiskAccess"));
                vec![
                    small(cx.t_with("settings.computerUse.approval.browser.noAccess", &name))
                        .text_color(muted)
                        .into_any_element(),
                    div().child(open).into_any_element(),
                ]
            }
            DebuggingState::Off => {
                let step = |number: usize, content: AnyElement| {
                    div()
                        .flex()
                        .gap(px(6.0))
                        .child(div().flex_none().child(format!("{number}.")))
                        .child(div().min_w_0().flex().flex_wrap().gap_x(px(4.0)).child(content))
                        .into_any_element()
                };
                let address = div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_x(px(4.0))
                    .child(cx.t("settings.computerUse.approval.browser.stepPaste"))
                    .child(
                        div()
                            .rounded(px(4.0))
                            .px(px(6.0))
                            .bg(colors.muted)
                            .font_family(crate::theme::fonts::MONO)
                            .child(browser.setup_url.clone()),
                    )
                    .into_any_element();
                let tick = div()
                    .flex()
                    .flex_wrap()
                    .gap_x(px(4.0))
                    .child(cx.t("settings.computerUse.approval.browser.stepTick"))
                    .child(strong("Allow remote debugging for this browser instance".into()))
                    .into_any_element();
                let copy_label = if cfg!(target_os = "macos") {
                    cx.t_with("settings.computerUse.approval.browser.copyAndOpen", &name)
                } else {
                    cx.t("settings.computerUse.approval.browser.copy")
                };
                let target = browser.clone();
                let copy = Button::new(("computer-browser-copy", index))
                    .variant(ButtonVariant::Outline)
                    .size(ButtonSize::Sm)
                    .on_click(cx.listener(move |_, _, _, cx| copy_and_open(&target, cx)))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(Icon::new("copy").size(14.0))
                            .child(copy_label),
                    );
                vec![
                    small(cx.t_with("settings.computerUse.approval.browser.hint", &name))
                        .text_color(muted)
                        .into_any_element(),
                    small("")
                        .text_color(muted)
                        .flex()
                        .flex_col()
                        .gap(px(5.0))
                        .child(step(1, address))
                        .child(step(2, tick))
                        .child(step(3, consent_note.into_any_element()))
                        .into_any_element(),
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(8.0))
                        .child(copy)
                        .child(
                            small(cx.t("settings.computerUse.approval.browser.live"))
                                .text_color(muted.opacity(0.8)),
                        )
                        .into_any_element(),
                ]
            }
        };
        div()
            .id(("computer-browser", index))
            .debug_selector(move || format!("computer-browser-{index}"))
            .flex()
            .flex_col()
            .gap(px(8.0))
            .rounded(px(6.0))
            .border_1()
            .border_color(colors.border.opacity(0.7))
            .p(px(12.0))
            .child(title)
            .children(body)
            .into_any_element()
    }
}

/// Copies the setup address and, on the Mac, brings the browser forward,
/// where the person opens a tab and pastes it.
fn copy_and_open(browser: &BrowserDebugging, cx: &mut Context<ComputerApprovals>) {
    cx.write_to_clipboard(ClipboardItem::new_string(browser.setup_url.clone()));
    #[cfg(target_os = "macos")]
    {
        let bundle_id = browser.bundle_id.clone();
        cx.background_executor()
            .spawn(async move {
                let _ = std::process::Command::new("/usr/bin/open")
                    .args(["-b", &bundle_id])
                    .status();
            })
            .detach();
    }
    Toaster::info(
        cx.t_with(
            "settings.computerUse.approval.browser.copied",
            &Args::default().with("browser", browser.browser.clone()),
        ),
        cx,
    );
}
