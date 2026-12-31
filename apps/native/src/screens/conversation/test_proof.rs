//! A test's result on the task's pull request, from its card: the button,
//! the line that says what became of it, and the dialog where the person
//! sees what goes and leaves out what should not. Nothing goes before that
//! OK (`crates/dcc-server/src/http_api/test_proof.rs`).

use std::collections::HashSet;
use std::path::Path;

use dcc_core::domain::test_proof::{ProofLanguage, ProofPick, TestProofState};
use dcc_core::domain::test_run::{TestFlowStatus, TestRun};
use gpui::{
    AnyElement, Context, Div, ObjectFit, SharedString, Stateful, div, img, prelude::*, px, rgba,
};

use super::ConversationView;
use super::image::size_of;
use super::test_run_card::{flow_row, quiet, tone};
use crate::data::audio_clip::format_time;
use crate::data::desktop_api::{ApiError, DesktopApi};
use crate::data::test_runs::{ProofLook, ProofSend, shots, video};
use crate::i18n::{Args, Locale, Translate};
use crate::theme::ActiveTheme;
use crate::ui::{Button, ButtonSize, ButtonVariant, Dialog, Icon, dialog_header, spinner};

/// The pull request of the task on screen, as the code column knows it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TestRequest {
    /// Its repository takes results: GitHub, with a remote.
    pub possible: bool,
    pub number: Option<u32>,
}

/// A picture or the video of a test, still kept on this computer.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Kept {
    /// A picture's number; `None` for the video.
    pub number: Option<u32>,
    /// What is drawn.
    pub picture: String,
    /// What a click plays, and its length.
    pub video: Option<(String, u32)>,
}

/// The video first, then the pictures. Gone after a while, or on the
/// machine that tested: no empty frames.
pub(super) fn kept(run: &TestRun, cx: &mut Context<ConversationView>) -> Vec<Kept> {
    let text = |path: &Path| path.to_string_lossy().into_owned();
    let mut found: Vec<Kept> = video(run)
        .map(|(file, poster)| Kept {
            number: None,
            picture: text(&poster),
            video: Some((text(&file), run.video.seconds)),
        })
        .into_iter()
        .collect();
    found.extend(shots(run).iter().zip(1..).map(|(path, number)| Kept {
        number: Some(number),
        picture: text(path),
        video: None,
    }));
    found.retain(|one| size_of(&one.picture, cx).is_some());
    found
}

/// One of them, with the play mark and the length on a video.
pub(super) fn tile(
    name: &'static str,
    index: usize,
    kept: &Kept,
    cx: &mut Context<ConversationView>,
) -> Stateful<Div> {
    let colors = &cx.theme().colors;
    let mark = kept.video.as_ref().map(|(_, seconds)| {
        let length = div()
            .absolute()
            .right(px(5.0))
            .bottom(px(5.0))
            .rounded(px(4.0))
            .bg(rgba(0x0000_00a6))
            .px(px(5.0))
            .text_size(px(10.0))
            .line_height(px(15.0))
            .text_color(gpui::white())
            .child(format_time(f64::from(*seconds)));
        let play = div()
            .size(px(28.0))
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x0000_008c))
            .child(Icon::new("play-filled").size(12.0).color(gpui::white()));
        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .child(play)
            .child(length)
    });
    div()
        .id(SharedString::from(format!("{name}-{}", kept.picture)))
        .debug_selector(move || format!("{name}-{index}"))
        .relative()
        .flex_1()
        .min_w_0()
        .h(px(74.0))
        .rounded(px(7.0))
        .overflow_hidden()
        .border_1()
        .border_color(colors.border)
        .bg(colors.muted)
        .cursor_pointer()
        .hover(|style| style.opacity(0.9))
        .child(
            img(std::path::PathBuf::from(&kept.picture))
                .size_full()
                .rounded(px(6.0))
                .object_fit(ObjectFit::Cover),
        )
        .children(mark)
}

/// Tiles in thirds, the last line's as wide as the others.
pub(super) fn thirds(tiles: Vec<Stateful<Div>>) -> Div {
    let mut lines = Vec::new();
    let mut tiles = tiles.into_iter().peekable();
    while tiles.peek().is_some() {
        let line: Vec<_> = tiles.by_ref().take(3).collect();
        let missing = 3 - line.len();
        lines.push(
            div()
                .flex()
                .gap(px(8.0))
                .children(line)
                .children((0..missing).map(|_| div().flex_1())),
        );
    }
    div().flex().flex_col().gap(px(8.0)).children(lines)
}

/// What the person is looking at before it goes.
struct Asking {
    run: TestRun,
    kept: Vec<Kept>,
    /// Which of them go.
    picked: Vec<bool>,
    look: Option<Result<ProofLook, SharedString>>,
}

#[derive(Default)]
pub(super) struct Proofs {
    request: TestRequest,
    asking: Option<Asking>,
    /// On their way now.
    sending: HashSet<String>,
    /// Waiting ones this window already sent once.
    tried: HashSet<(String, u32)>,
}

impl Proofs {
    pub(super) fn is_sending(&self, id: &str) -> bool {
        self.sending.contains(id)
    }
}

pub(crate) fn language(cx: &gpui::App) -> ProofLanguage {
    match cx.global::<crate::i18n::I18n>().locale() {
        Locale::En => ProofLanguage::En,
        Locale::PtBr => ProofLanguage::Pt,
    }
}

fn numbered(key: &str, number: u32, cx: &gpui::App) -> SharedString {
    cx.t_with(key, &Args::default().with("number", number.to_string()))
}

impl ConversationView {
    fn proof_api(&self, cx: &gpui::App) -> Option<DesktopApi> {
        self.composer
            .read(cx)
            .endpoint
            .clone()
            .or_else(DesktopApi::load)
    }

    fn proof_session(&self) -> Option<String> {
        self.data.as_ref()?.session_id.clone()
    }

    /// The task's pull request changed: the cards say its number, and what
    /// was waiting for it goes.
    pub fn set_test_request(&mut self, request: TestRequest, cx: &mut Context<Self>) {
        if self.proofs.request != request {
            self.proofs.request = request;
            cx.notify();
        }
        let Some(number) = request.number.filter(|_| request.possible) else {
            return;
        };
        let waiting: Vec<TestRun> = self
            .data
            .iter()
            .flat_map(|data| data.rows.iter())
            .filter_map(|row| row.test_run.as_ref())
            .filter(|run| run.proof.state == TestProofState::Waiting && run.can_prove())
            .cloned()
            .collect();
        for run in waiting {
            if self.proofs.tried.insert((run.id.clone(), number)) {
                self.send_proof(run.id, ProofSend::Send(run.proof.pick), cx);
            }
        }
    }

    fn send_proof(&mut self, id: String, what: ProofSend, cx: &mut Context<Self>) {
        let Some(session) = self.proof_session() else {
            return;
        };
        if !self.proofs.sending.insert(id.clone()) {
            return;
        }
        let api = self.proof_api(cx);
        self.tests.clear_error(&id);
        cx.notify();
        cx.spawn(async move |this, cx| {
            let (test, result) = (id.clone(), {
                let id = id.clone();
                cx.background_executor()
                    .spawn(async move {
                        api.ok_or(ApiError::DesktopClosed)?
                            .send_proof(&id, &session, &what)
                    })
                    .await
            });
            let _ = this.update(cx, |view, cx| {
                view.proofs.sending.remove(&test);
                if let Err(error) = result {
                    let text = SharedString::from(error.text(cx));
                    view.tests.set_error(test, text);
                }
                view.refresh_now(cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn ask_proof(&mut self, run: &TestRun, cx: &mut Context<Self>) {
        let Some(session) = self.proof_session() else {
            return;
        };
        let kept = kept(run, cx);
        self.proofs.asking = Some(Asking {
            run: run.clone(),
            picked: vec![true; kept.len()],
            kept,
            look: None,
        });
        cx.notify();
        let (api, id) = (self.proof_api(cx), run.id.clone());
        cx.spawn(async move |this, cx| {
            let look = {
                let id = id.clone();
                cx.background_executor()
                    .spawn(async move {
                        api.ok_or(ApiError::DesktopClosed)?
                            .look_at_proof(&id, &session)
                    })
                    .await
            };
            let _ = this.update(cx, |view, cx| {
                let look = look.map_err(|error| SharedString::from(error.text(cx)));
                if let Some(asking) = view.proofs.asking.as_mut().filter(|now| now.run.id == id) {
                    asking.look = Some(look);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// A state of its own for the pictures: the pull request known, and
    /// the dialog open on a private or a public repository.
    #[cfg(test)]
    pub(super) fn show_proof(&mut self, dialog: Option<&str>, opened: bool, cx: &mut Context<Self>) {
        self.proofs.request = TestRequest {
            possible: true,
            number: opened.then_some(1413),
        };
        let (Some(kind), Some(data)) = (dialog, &self.data) else {
            return;
        };
        let run = data.rows.iter().find_map(|row| row.test_run.clone()).unwrap();
        let kept = kept(&run, cx);
        let private = kind == "private";
        self.proofs.asking = Some(Asking {
            run,
            picked: (0..kept.len()).map(|at| private || at > 0).collect(),
            kept,
            look: Some(Ok(ProofLook {
                number: 1413,
                repository: "loja-exemplo/checkout-integracao-trevofy-v2".into(),
                private,
            })),
        });
        cx.notify();
    }

    fn pick_proof(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(picked) = self
            .proofs
            .asking
            .as_mut()
            .and_then(|asking| asking.picked.get_mut(index))
        {
            *picked = !*picked;
            cx.notify();
        }
    }

    fn confirm_proof(&mut self, cx: &mut Context<Self>) {
        let Some(asking) = self.proofs.asking.take() else {
            return;
        };
        let going = || {
            asking
                .kept
                .iter()
                .zip(&asking.picked)
                .filter_map(|(kept, picked)| picked.then_some(kept))
        };
        let pick = ProofPick {
            shots: going().filter_map(|kept| kept.number).collect(),
            video: going().any(|kept| kept.video.is_some()),
            language: language(cx),
        };
        self.send_proof(asking.run.id, ProofSend::Send(pick), cx);
    }

    /// `.dlg`: what goes, before it goes.
    pub(super) fn proof_dialog(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let asking = self.proofs.asking.as_ref()?;
        let look = asking.look.as_ref().and_then(|look| look.as_ref().ok());
        // What the server found; the column's until it answers.
        let number = look.map_or(self.proofs.request.number.unwrap_or(0), |look| look.number);
        let title = if number == 0 {
            cx.t("testRun.proof.takeLater")
        } else {
            numbered("testRun.proof.take", number, cx)
        };
        let about = match &asking.look {
            None => cx.t("testRun.proof.looking"),
            Some(Err(error)) => error.clone(),
            Some(Ok(look)) => cx.t_with(
                if number == 0 {
                    "testRun.proof.aboutLater"
                } else {
                    "testRun.proof.about"
                },
                &Args::default().with("repository", look.repository.clone()),
            ),
        };
        let kept = asking.kept.clone();
        let picked = asking.picked.clone();
        let flows = asking.run.flows.clone();
        let not_tested = asking.run.not_tested.join("; ");
        let private = look.map(|look| look.private);
        let tiles: Vec<Stateful<Div>> = kept
            .iter()
            .zip(&picked)
            .enumerate()
            .map(|(index, (one, picked))| {
                tile("proof-pick", index, one, cx)
                    .on_click(cx.listener(move |view, _, _, cx| view.pick_proof(index, cx)))
                    .child(check(*picked, cx))
            })
            .collect();
        let colors = cx.theme().colors.clone();
        let result = div()
            .debug_selector(|| "proof-result".into())
            .overflow_hidden()
            .rounded(px(9.0))
            .border_1()
            .border_color(colors.border)
            // The first row's line would double the box's own.
            .child(
                div()
                    .mt(px(-1.0))
                    .children(flows.iter().map(|flow| flow_row(flow, cx)))
                    .when(!not_tested.is_empty(), |rows| {
                        let args = Args::default().with("items", not_tested.clone());
                        rows.child(
                            div()
                                .px(px(15.0))
                                .py(px(9.0))
                                .border_t_1()
                                .border_color(colors.border)
                                .child(quiet(cx.t_with("testRun.notTested", &args), cx)),
                        )
                    }),
            );
        let notice = private.filter(|_| !kept.is_empty()).map(|private| {
            let amber = tone(TestFlowStatus::Blocked, cx);
            let (icon, key) = if private {
                ("eye", "testRun.proof.private")
            } else {
                ("circle-alert", "testRun.proof.public")
            };
            let color = if private { colors.muted_foreground } else { amber };
            div()
                .debug_selector(move || {
                    if private { "proof-private" } else { "proof-public" }.into()
                })
                .flex()
                .items_start()
                .gap(px(8.0))
                .text_size(px(12.0))
                .line_height(px(17.0))
                .when(private, |line| line.text_color(colors.muted_foreground))
                .when(!private, |line| {
                    line.px(px(10.0))
                        .py(px(8.0))
                        .rounded(px(9.0))
                        .bg(amber.opacity(0.12))
                })
                .child(
                    div()
                        .flex_none()
                        .mt(px(2.0))
                        .child(Icon::new(icon).size(13.0).color(color)),
                )
                .child(div().flex_1().min_w_0().child(cx.t(key)))
        });
        let actions = div()
            .flex()
            .justify_end()
            .gap(px(8.0))
            .child(
                Button::new("proof-cancel")
                    .variant(ButtonVariant::Ghost)
                    .size(ButtonSize::Sm)
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.proofs.asking = None;
                        cx.notify();
                    }))
                    .child(cx.t("testRun.proof.cancel")),
            )
            .child(
                Button::new("proof-confirm")
                    .variant(ButtonVariant::Default)
                    .size(ButtonSize::Sm)
                    .disabled(look.is_none())
                    .on_click(cx.listener(|view, _, _, cx| view.confirm_proof(cx)))
                    .child(cx.t(if number == 0 {
                        "testRun.proof.confirmLater"
                    } else {
                        "testRun.proof.confirm"
                    })),
            );
        let this = cx.entity().downgrade();
        Some(
            Dialog::new("test-proof", move |_, cx| {
                let _ = this.update(cx, |view, cx| {
                    view.proofs.asking = None;
                    cx.notify();
                });
            })
            .max_width(560.0)
            .child(
                div()
                    .debug_selector(|| "test-proof-dialog".into())
                    .flex()
                    .flex_col()
                    .gap(px(12.0))
                    .text_size(px(13.0))
                    .line_height(px(19.0))
                    .child(dialog_header(title, Some(about), cx))
                    .when(!tiles.is_empty(), |body| {
                        body.child(thirds(tiles))
                            .child(quiet(cx.t("testRun.proof.pick"), cx))
                    })
                    .child(result)
                    .children(notice)
                    .child(actions),
            )
            .into_any_element(),
        )
    }
}

/// `.ck`, on a picture's corner.
fn check(on: bool, cx: &gpui::App) -> Div {
    let colors = &cx.theme().colors;
    div()
        .absolute()
        .left(px(6.0))
        .top(px(6.0))
        .size(px(18.0))
        .rounded(px(5.0))
        .border_1()
        .flex()
        .items_center()
        .justify_center()
        .map(|mark| {
            if on {
                mark.bg(colors.primary)
                    .border_color(colors.primary)
                    .child(
                        Icon::new("check")
                            .size(12.0)
                            .color(colors.primary_foreground),
                    )
            } else {
                mark.bg(colors.background)
                    .border_color(colors.muted_foreground)
            }
        })
}

/// What the card says and offers about the pull request.
#[derive(Default)]
pub(super) struct ProofParts {
    pub row: Option<AnyElement>,
    pub buttons: Vec<AnyElement>,
    /// "Testar de novo" is the way forward: it is drawn as such.
    pub again_first: bool,
}

/// `.pr`: a sign, a line and what can be done about it.
fn row(sign: AnyElement, text: SharedString, action: Option<AnyElement>, cx: &gpui::App) -> AnyElement {
    div()
        .debug_selector(|| "test-proof-row".into())
        .flex()
        .items_start()
        .gap(px(10.0))
        .px(px(15.0))
        .py(px(9.0))
        .border_t_1()
        .border_color(cx.theme().colors.border)
        .child(div().flex_none().mt(px(3.0)).child(sign))
        .child(div().flex_1().min_w_0().child(text))
        .children(action.map(|action| div().flex_none().child(action)))
        .into_any_element()
}

/// `Não levar`, `Ver no GitHub`: quiet words at the end of a row.
fn link(name: &'static str, icon: Option<&'static str>, text: SharedString, cx: &gpui::App) -> Stateful<Div> {
    let colors = &cx.theme().colors;
    let foreground = colors.foreground;
    div()
        .id(name)
        .debug_selector(move || name.into())
        .flex()
        .items_center()
        .gap(px(5.0))
        .text_size(px(12.0))
        .text_color(colors.muted_foreground)
        .cursor_pointer()
        .hover(move |style| style.text_color(foreground))
        .children(icon.map(|icon| Icon::new(icon).size(12.0)))
        .child(text)
}

pub(super) fn proof_parts(
    view: &ConversationView,
    run: &TestRun,
    latest: bool,
    cx: &mut Context<ConversationView>,
) -> ProofParts {
    let mut parts = ProofParts::default();
    let request = view.proofs.request;
    let muted = cx.theme().colors.muted_foreground;
    let pull = |color| {
        Icon::new("git-pull-request-arrow")
            .size(14.0)
            .color(color)
            .into_any_element()
    };
    if view.proofs.is_sending(&run.id) {
        let text = match request.number {
            Some(number) => numbered("testRun.proof.sending", number, cx),
            None => cx.t("testRun.proof.saving"),
        };
        let spin = spinner(SharedString::from(format!("proof-spin-{}", run.id)), 13.0);
        parts.row = Some(row(spin.into_any_element(), text, None, cx));
        return parts;
    }
    if run.proof.state == TestProofState::Sent {
        let url = run.proof.url.clone();
        let open = (!url.is_empty()).then(|| {
            link(
                "test-proof-open",
                Some("external-link"),
                cx.t("testRun.proof.open"),
                cx,
            )
            .on_click(move |_, _, cx| cx.open_url(&url))
            .into_any_element()
        });
        let sent = numbered("testRun.proof.sent", run.proof.number, cx);
        let text = if run.proof.error.is_empty() {
            sent
        } else {
            let args = Args::default().with("error", run.proof.error.clone());
            format!("{sent}. {}", cx.t_with("testRun.proof.missing", &args)).into()
        };
        parts.row = Some(row(pull(tone(TestFlowStatus::Passed, cx)), text, open, cx));
        return parts;
    }
    if !latest {
        return parts;
    }
    if !run.can_prove() {
        let asked = run.proof.state != TestProofState::None || request.possible;
        if run.outdated && asked && run.phase != dcc_core::domain::test_run::TestRunPhase::Blocked {
            parts.row = Some(row(pull(muted), cx.t("testRun.proof.outdated"), None, cx));
            parts.again_first = true;
        }
        return parts;
    }
    let button = |name: &'static str, first: bool| {
        Button::new(name)
            .variant(if first {
                ButtonVariant::Default
            } else {
                ButtonVariant::Outline
            })
            .size(ButtonSize::Sm)
    };
    let resend = |name, first, text: SharedString, what: ProofSend, cx: &mut Context<ConversationView>| {
        let id = run.id.clone();
        button(name, first)
            .child(text)
            .on_click(cx.listener(move |view, _, _, cx| {
                view.send_proof(id.clone(), what.clone(), cx);
            }))
            .into_any_element()
    };
    let alert = Icon::new("circle-alert")
        .size(14.0)
        .color(tone(TestFlowStatus::Blocked, cx))
        .into_any_element();
    let pick = run.proof.pick.clone();
    match run.proof.state {
        TestProofState::Waiting => {
            let id = run.id.clone();
            let forget = link("test-proof-forget", None, cx.t("testRun.proof.forget"), cx)
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.send_proof(id.clone(), ProofSend::Forget, cx);
                }))
                .into_any_element();
            let text = cx.t("testRun.proof.waiting");
            parts.row = Some(row(pull(muted), text, Some(forget), cx));
        }
        TestProofState::OldCli => {
            parts.row = Some(row(alert, cx.t("testRun.proof.oldCli"), None, cx));
            let text = cx.t("testRun.proof.install");
            let what = ProofSend::Install(pick);
            parts.buttons.push(resend("test-proof-install", true, text, what, cx));
        }
        TestProofState::Failed => {
            let args = Args::default().with("error", run.proof.error.clone());
            parts.row = Some(row(alert, cx.t_with("testRun.proof.failed", &args), None, cx));
            let only_text = ProofPick {
                language: pick.language,
                ..Default::default()
            };
            let had_files = pick != only_text;
            let text = cx.t("testRun.proof.retry");
            let again = ProofSend::Send(pick);
            parts.buttons.push(resend("test-proof-retry", true, text, again, cx));
            if had_files {
                let text = cx.t("testRun.proof.textOnly");
                let what = ProofSend::Send(only_text);
                parts.buttons.push(resend("test-proof-text", false, text, what, cx));
            }
        }
        _ if request.possible => {
            let text = match request.number {
                Some(number) => numbered("testRun.proof.take", number, cx),
                None => cx.t("testRun.proof.takeLater"),
            };
            let first = run.phase == dcc_core::domain::test_run::TestRunPhase::Passed;
            let color = if first {
                cx.theme().colors.primary_foreground
            } else {
                cx.theme().colors.foreground
            };
            let run = run.clone();
            parts.buttons.push(
                button("test-proof-take", first)
                    .child(Icon::new("git-pull-request-arrow").size(13.0).color(color))
                    .child(text)
                    .on_click(cx.listener(move |view, _, _, cx| view.ask_proof(&run, cx)))
                    .into_any_element(),
            );
        }
        _ => {}
    }
    parts
}
