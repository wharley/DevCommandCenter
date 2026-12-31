//! A test an agent does as a person would (`dcc_test_start`), in the
//! conversation: the OK it asks for, what it is doing, what it needs from
//! the person, and how each flow ended, with the pictures.

use std::collections::HashMap;

use dcc_core::domain::test_proof::TestVideoState;
use dcc_core::domain::test_run::{
    MAX_RETRIES, TestCode, TestDeployState, TestFlowStatus, TestRun, TestRunFlow, TestRunPhase, TestSignIn,
};
use gpui::{
    AnyElement, Context, FontWeight, Hsla, SharedString, Window, div, prelude::*, px,
};

use super::ConversationView;
use super::system_rows::centered;
use super::test_code::code_row;
use super::test_files::Bringing;
use super::test_proof::{Kept, kept, proof_parts, thirds, tile};
use crate::data::desktop_api::{ApiError, DesktopApi};
use crate::data::test_runs::TestAnswer;
use crate::i18n::{Args, Translate};
use crate::theme::ActiveTheme;
use crate::theme::tailwind as tw;
use crate::ui::{Button, ButtonSize, ButtonVariant, Icon, spinner};

/// Pictures shown before "Ver prints".
const FIRST_SHOTS: usize = 3;

/// The answer on its way and what went wrong with the last one.
#[derive(Default)]
pub(super) struct TestCards {
    busy: Option<String>,
    errors: HashMap<String, SharedString>,
}

impl TestCards {
    pub(super) fn clear_error(&mut self, id: &str) {
        self.errors.remove(id);
    }

    pub(super) fn set_error(&mut self, id: String, text: SharedString) {
        self.errors.insert(id, text);
    }
}

impl ConversationView {
    fn answer_test(&mut self, id: String, answer: TestAnswer, cx: &mut Context<Self>) {
        let test = id.clone();
        self.send_to_test(id, cx, move |api| api.answer_test(&test, answer));
    }

    pub(super) fn test_busy(&self) -> bool {
        self.tests.busy.is_some()
    }

    /// One thing at a time from the card of `id` to the test.
    pub(super) fn send_to_test(
        &mut self,
        id: String,
        cx: &mut Context<Self>,
        send: impl FnOnce(DesktopApi) -> Result<(), ApiError> + Send + 'static,
    ) {
        if self.tests.busy.is_some() {
            return;
        }
        let api = self
            .composer
            .read(cx)
            .endpoint
            .clone()
            .or_else(DesktopApi::load);
        self.tests.busy = Some(id.clone());
        self.tests.errors.remove(&id);
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { send(api.ok_or(ApiError::DesktopClosed)?) })
                .await;
            let _ = this.update(cx, |view, cx| {
                view.tests.busy = None;
                if let Err(error) = result {
                    let text = match &error {
                        ApiError::AlreadyAnswered => Translate::t(&**cx, "testRun.gone"),
                        other => SharedString::from(other.to_string()),
                    };
                    view.tests.errors.insert(id, text);
                } else {
                    // One that did not get there stays, to be sent again.
                    view.forget_code();
                }
                view.refresh_now(cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// "Testar de novo": the person's own message, sent as it is.
    fn test_again(&mut self, run: &TestRun, cx: &mut Context<Self>) {
        let flows = names(run);
        let prompt = Translate::t_with(
            &**cx,
            "testRun.againPrompt",
            &Args::default().with("flows", flows),
        );
        self.composer
            .update(cx, |composer, cx| composer.send_text(&prompt, cx));
    }
}

fn names(run: &TestRun) -> String {
    run.flows
        .iter()
        .map(|flow| flow.name.as_str())
        .collect::<Vec<_>>()
        .join(", ")
}

/// `localhost:3000/entrar`: where it opens, with no scheme nor query.
fn place(run: &TestRun) -> String {
    let url = run
        .url
        .trim_start_matches("https://")
        .trim_start_matches("http://");
    let url = url.split(['?', '#']).next().unwrap_or(url);
    let url = url.trim_end_matches('/');
    [run.environment.as_str(), url]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" · ")
}

/// "Homologação · commit 4f1c2a9".
fn origin(run: &TestRun, cx: &gpui::App) -> SharedString {
    let commit: String = run.commit.chars().take(7).collect();
    if commit.is_empty() {
        return place(run).into();
    }
    let commit = cx.t_with("testRun.commit", &Args::default().with("commit", commit));
    if run.environment.is_empty() {
        commit
    } else {
        format!("{} · {commit}", run.environment).into()
    }
}

/// With the machine that tests, said first.
fn on_machine(view: &ConversationView, text: SharedString) -> SharedString {
    match view.test_machine() {
        Some((_, name)) if text.is_empty() => name.into(),
        Some((_, name)) => format!("{name} · {text}").into(),
        None => text,
    }
}

/// The three colors a result has, readable on both themes.
pub(super) fn tone(status: TestFlowStatus, cx: &gpui::App) -> Hsla {
    let dark = cx.theme().appearance == crate::theme::Appearance::Dark;
    match (status, dark) {
        (TestFlowStatus::Passed, false) => tw::EMERALD_600.hsla(),
        (TestFlowStatus::Passed, true) => tw::EMERALD_400.hsla(),
        (TestFlowStatus::Failed, false) => tw::RED_600.hsla(),
        (TestFlowStatus::Failed, true) => tw::RED_400.hsla(),
        (TestFlowStatus::Blocked, false) => tw::AMBER_600.hsla(),
        (TestFlowStatus::Blocked, true) => tw::AMBER_400.hsla(),
        (TestFlowStatus::Pending, _) => cx.theme().colors.muted_foreground,
    }
}

fn sign(status: TestFlowStatus, size: f32, cx: &gpui::App) -> Icon {
    Icon::new(match status {
        TestFlowStatus::Passed => "circle-check",
        TestFlowStatus::Failed => "circle-x",
        TestFlowStatus::Blocked => "circle-alert",
        TestFlowStatus::Pending => "circle",
    })
    .size(size)
    .color(tone(status, cx))
}

/// `.crd .h`: a sign, what is going on and a line about it.
fn header(
    sign: AnyElement,
    title: SharedString,
    text: SharedString,
    action: Option<AnyElement>,
    cx: &gpui::App,
) -> AnyElement {
    div()
        .flex()
        .items_start()
        .gap(px(11.0))
        .px(px(15.0))
        .pt(px(13.0))
        .pb(px(11.0))
        .child(div().flex_none().mt(px(3.0)).child(sign))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .text_size(px(14.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(title),
                )
                .when(!text.is_empty(), |body| {
                    body.child(
                        div()
                            .debug_selector(|| "test-run-line".into())
                            .text_color(cx.theme().colors.muted_foreground)
                            .child(text),
                    )
                }),
        )
        .children(action.map(|action| div().flex_none().child(action)))
        .into_any_element()
}

/// `.crd .kvs`: one thing the person is agreeing to.
fn fact(name: SharedString, value: impl IntoElement, cx: &gpui::App) -> AnyElement {
    div()
        .flex()
        .gap(px(12.0))
        .text_size(px(12.5))
        .child(
            div()
                .flex_none()
                .w(px(84.0))
                .text_color(cx.theme().colors.muted_foreground)
                .child(name),
        )
        .child(div().flex_1().min_w_0().child(value))
        .into_any_element()
}

/// `.fl`: a flow and what was seen in it.
pub(super) fn flow_row(flow: &TestRunFlow, cx: &gpui::App) -> AnyElement {
    let colors = &cx.theme().colors;
    let note: SharedString = if !flow.note.is_empty() {
        flow.note.clone().into()
    } else if flow.steps > 0 {
        cx.t_with("testRun.steps", &Args::count(i64::from(flow.steps)))
    } else {
        "".into()
    };
    div()
        .flex()
        .items_start()
        .gap(px(10.0))
        .px(px(15.0))
        .py(px(9.0))
        .border_t_1()
        .border_color(colors.border)
        .child(
            div()
                .flex_none()
                .mt(px(2.0))
                .child(sign(flow.status, 15.0, cx)),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(flow.name.clone())
                .when(!note.is_empty(), |body| {
                    body.child(
                        div()
                            .text_size(px(12.0))
                            .text_color(colors.muted_foreground)
                            .child(note),
                    )
                }),
        )
        .into_any_element()
}

/// "Entrar na conta", while DCC signs the test account in and after.
fn sign_in_row(run: &TestRun, cx: &gpui::App) -> Option<AnyElement> {
    let (status, note) = match run.sign_in {
        TestSignIn::Person | TestSignIn::Ready => return None,
        TestSignIn::Filling => (TestFlowStatus::default(), cx.t("testRun.signingIn")),
        TestSignIn::Entered => (
            TestFlowStatus::Passed,
            cx.t("testRun.signedIn"),
        ),
        TestSignIn::Stopped => (TestFlowStatus::Blocked, cx.t("testRun.notSignedIn")),
        TestSignIn::TakenOver => (TestFlowStatus::default(), cx.t("testRun.takenOver")),
    };
    let row = TestRunFlow {
        name: cx
            .t_with(
                "testRun.signIn",
                &Args::default().with("name", run.account.clone()),
            )
            .to_string(),
        note: note.to_string(),
        status,
        ..Default::default()
    };
    let line = div()
        .debug_selector(|| "test-run-sign-in".into())
        .child(flow_row(&row, cx));
    Some(line.into_any_element())
}

/// The commit's deploy: waited for, or ready and after how long.
fn deploy_row(run: &TestRun, cx: &gpui::App) -> Option<AnyElement> {
    let (status, key) = match run.deploy.state {
        TestDeployState::Waiting => (TestFlowStatus::Pending, "testRun.deployWaiting"),
        TestDeployState::Ready => (TestFlowStatus::Passed, "testRun.deployReady"),
        _ => return None,
    };
    let waited = run.deploy.waited;
    let note = if run.deploy.state == TestDeployState::Ready && waited > 1 {
        let time = if waited < 60 {
            format!("{waited} s")
        } else {
            format!("{} min {} s", waited / 60, waited % 60)
        };
        cx.t_with("testRun.deployWaited", &Args::default().with("time", time))
            .to_string()
    } else {
        String::new()
    };
    let row = TestRunFlow {
        name: cx.t(key).to_string(),
        note,
        status,
        ..Default::default()
    };
    let line = div()
        .debug_selector(|| "test-run-deploy".into())
        .child(flow_row(&row, cx));
    Some(line.into_any_element())
}

/// The deploy stopped the test: which way, and what its service says.
fn deploy_problem(run: &TestRun, cx: &gpui::App) -> Option<SharedString> {
    let key = match run.deploy.state {
        TestDeployState::Failed => "testRun.deployFailed",
        TestDeployState::Missing => "testRun.deployMissing",
        _ => return None,
    };
    let note = run.deploy.note.as_str();
    Some(if note.is_empty() || run.deploy.state == TestDeployState::Missing {
        cx.t(key)
    } else {
        format!("{} · {note}", cx.t(key)).into()
    })
}

/// `.crd .f`.
fn footer(items: Vec<AnyElement>, cx: &gpui::App) -> AnyElement {
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(8.0))
        .px(px(15.0))
        .py(px(10.0))
        .border_t_1()
        .border_color(cx.theme().colors.border)
        .children(items)
        .into_any_element()
}

pub(super) fn quiet(text: SharedString, cx: &gpui::App) -> AnyElement {
    div()
        .min_w_0()
        .text_size(px(12.0))
        .text_color(cx.theme().colors.muted_foreground)
        .child(text)
        .into_any_element()
}

/// One of the card's answers.
fn answer(
    view: &ConversationView,
    run: &TestRun,
    name: &'static str,
    key: &str,
    answer: TestAnswer,
    variant: ButtonVariant,
    cx: &mut Context<ConversationView>,
) -> AnyElement {
    let id = run.id.clone();
    Button::new(SharedString::from(format!("test-run-{name}")))
        .variant(variant)
        .size(ButtonSize::Sm)
        .disabled(view.tests.busy.is_some())
        .on_click(cx.listener(move |view, _, _, cx| view.answer_test(id.clone(), answer, cx)))
        .child(cx.t(key))
        .into_any_element()
}

/// The video and the pictures; a click plays it or opens one in full.
fn pictures(all: &[Kept], cx: &mut Context<ConversationView>) -> AnyElement {
    let tiles = all
        .iter()
        .enumerate()
        .map(|(index, one)| {
            let open = one.clone();
            tile("test-shot", index, one, cx).on_click(cx.listener(move |view, _, _, cx| {
                if let Some((file, _)) = &open.video {
                    cx.open_with_system(std::path::Path::new(file));
                    return;
                }
                view.image_open = Some(open.picture.clone());
                cx.notify();
            }))
        })
        .collect();
    thirds(tiles)
        .debug_selector(|| "test-run-shots".into())
        .px(px(15.0))
        .pt(px(2.0))
        .pb(px(13.0))
        .into_any_element()
}

pub(super) fn test_run_card(
    view: &ConversationView,
    run: &TestRun,
    window: &mut Window,
    cx: &mut Context<ConversationView>,
) -> AnyElement {
    let mut parts: Vec<AnyElement> = Vec::new();
    match run.phase {
        TestRunPhase::Asking => asking(view, run, &mut parts, cx),
        TestRunPhase::Running => {
            let stop = answer(
                view,
                run,
                "stop",
                "testRun.stop",
                TestAnswer::Stop,
                ButtonVariant::Outline,
                cx,
            );
            parts.push(header(
                spinner(SharedString::from(format!("test-spin-{}", run.id)), 14.0)
                    .into_any_element(),
                cx.t("testRun.running"),
                origin(run, cx),
                Some(stop),
                cx,
            ));
            parts.extend(deploy_row(run, cx));
            parts.extend(sign_in_row(run, cx));
            parts.extend(run.flows.iter().map(|flow| flow_row(flow, cx)));
        }
        TestRunPhase::NeedsPerson => {
            let code = run.code != TestCode::None;
            let title: SharedString = if code || run.needs.is_empty() {
                cx.t("testRun.needs")
            } else {
                run.needs.clone().into()
            };
            let text = if code {
                run.needs.clone().into()
            } else {
                cx.t("testRun.needsHint")
            };
            parts.push(header(
                Icon::new("user-round-check")
                    .size(16.0)
                    .color(tone(TestFlowStatus::Blocked, cx))
                    .into_any_element(),
                title,
                text,
                None,
                cx,
            ));
            if code {
                parts.push(code_row(view, run, window, cx));
                parts.push(
                    div()
                        .px(px(15.0))
                        .pb(px(11.0))
                        .child(quiet(cx.t("testRun.orOnPage"), cx))
                        .into_any_element(),
                );
            }
            // With a code to give, "Usar código" is the way forward.
            let done = if code {
                ButtonVariant::Outline
            } else {
                ButtonVariant::Default
            };
            let items = vec![
                answer(
                    view,
                    run,
                    "done",
                    "testRun.done",
                    TestAnswer::Done,
                    done,
                    cx,
                ),
                answer(
                    view,
                    run,
                    "stop",
                    "testRun.stopTest",
                    TestAnswer::Stop,
                    ButtonVariant::Outline,
                    cx,
                ),
            ];
            parts.push(footer(items, cx));
        }
        TestRunPhase::Declined | TestRunPhase::Stopped => {
            let key = if run.phase == TestRunPhase::Declined {
                "testRun.declined"
            } else {
                "testRun.stopped"
            };
            return centered(
                div()
                    .debug_selector(|| "test-run-closed".into())
                    .w_full()
                    .max_w(px(672.0))
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .text_size(px(12.5))
                    .text_color(cx.theme().colors.muted_foreground)
                    .child(Icon::new("circle-stop").size(14.0))
                    .child(div().min_w_0().child(cx.t(key))),
            )
            .into_any_element();
        }
        TestRunPhase::Passed | TestRunPhase::Failed | TestRunPhase::Blocked => {
            ended(view, run, &mut parts, cx)
        }
    }
    if let Some(error) = view.tests.errors.get(&run.id) {
        parts.push(
            div()
                .debug_selector(|| "test-run-error".into())
                .px(px(15.0))
                .pb(px(11.0))
                .text_size(px(12.0))
                .text_color(tone(TestFlowStatus::Failed, cx))
                .child(error.clone())
                .into_any_element(),
        );
    }
    let colors = &cx.theme().colors;
    let edge = if run.phase == TestRunPhase::NeedsPerson {
        tw::AMBER_500.alpha(0.5)
    } else {
        colors.border
    };
    centered(
        div()
            .debug_selector(|| "test-run-card".into())
            .w_full()
            .max_w(px(672.0))
            .overflow_hidden()
            .rounded(px(13.0))
            .border_1()
            .border_color(edge)
            .bg(colors.card)
            .text_size(px(13.0))
            .line_height(px(19.0))
            .text_color(colors.foreground)
            .children(parts),
    )
    .into_any_element()
}

fn asking(
    view: &ConversationView,
    run: &TestRun,
    parts: &mut Vec<AnyElement>,
    cx: &mut Context<ConversationView>,
) {
    let muted = cx.theme().colors.muted_foreground;
    parts.push(header(
        Icon::new("circle-check-big")
            .size(16.0)
            .color(muted)
            .into_any_element(),
        cx.t("testRun.ask"),
        cx.t(if run.production {
            "testRun.production"
        } else {
            "testRun.askText"
        }),
        None,
        cx,
    ));
    // A published address is only known after the OK.
    let at = if run.url.is_empty() && run.command.is_empty() && !run.commit.is_empty() {
        let commit: String = run.commit.chars().take(7).collect();
        let deploy = cx.t_with("testRun.ofCommit", &Args::default().with("commit", commit));
        format!("{} · {deploy}", run.environment)
    } else {
        place(run)
    };
    let mut facts = vec![fact(cx.t("testRun.where"), SharedString::from(at), cx)];
    if !run.command.is_empty() {
        facts.push(fact(
            cx.t("testRun.runs"),
            div()
                .debug_selector(|| "test-run-command".into())
                .font_family(cx.theme().fonts.mono.clone())
                .text_size(px(12.0))
                .child(run.command.clone())
                .into_any_element(),
            cx,
        ));
    }
    if !run.account.is_empty() {
        facts.push(fact(
            cx.t("testRun.account"),
            SharedString::from(format!(
                "{} · {}",
                run.account,
                cx.t(if run.sign_in == TestSignIn::Person {
                    "testRun.accountOnce"
                } else {
                    "testRun.accountAlone"
                })
            )),
            cx,
        ));
    }
    if !run.flows.is_empty() {
        facts.push(fact(cx.t("testRun.willTest"), SharedString::from(names(run)), cx));
    }
    if run.unasked {
        facts.push(fact(
            cx.t("testRun.unaskedShort"),
            div()
                .debug_selector(|| "test-run-unasked".into())
                .child(cx.t("testRun.unasked"))
                .into_any_element(),
            cx,
        ));
    }
    facts.push(fact(
        cx.t("testRun.willAsk"),
        cx.t(match (run.sign_in, run.unasked) {
            (TestSignIn::Person, false) => "testRun.willAskText",
            (TestSignIn::Person, true) => "testRun.willAskOnceUnasked",
            (_, false) => "testRun.willAskAlone",
            (_, true) => "testRun.willAskUnasked",
        }),
        cx,
    ));
    parts.push(
        div()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .px(px(15.0))
            .pt(px(2.0))
            .pb(px(13.0))
            .children(facts)
            .into_any_element(),
    );
    let items = vec![
        answer(
            view,
            run,
            "start",
            "testRun.start",
            TestAnswer::Start,
            ButtonVariant::Default,
            cx,
        ),
        answer(
            view,
            run,
            "decline",
            "testRun.notNow",
            TestAnswer::Decline,
            ButtonVariant::Outline,
            cx,
        ),
        div().flex_1().into_any_element(),
        quiet(
            cx.t(if run.production {
                "testRun.onlyThis"
            } else {
                "testRun.forTask"
            }),
            cx,
        ),
    ];
    parts.push(footer(items, cx));
}

fn ended(
    view: &ConversationView,
    run: &TestRun,
    parts: &mut Vec<AnyElement>,
    cx: &mut Context<ConversationView>,
) {
    let (status, title) = match run.phase {
        TestRunPhase::Passed => (TestFlowStatus::Passed, "testRun.passed"),
        TestRunPhase::Failed => (TestFlowStatus::Failed, "testRun.failed"),
        _ => (TestFlowStatus::Blocked, "testRun.blocked"),
    };
    parts.push(header(
        sign(status, 17.0, cx).into_any_element(),
        cx.t(title),
        deploy_problem(run, cx).unwrap_or_else(|| on_machine(view, origin(run, cx))),
        None,
        cx,
    ));
    let no_deploy = deploy_problem(run, cx).is_some();
    let kept = kept(run, cx);
    let toggle = SharedString::from(format!("test-shots-{}", run.id));
    let all = view.is_open(&toggle);
    if !kept.is_empty() {
        let shown = if all { kept.len() } else { FIRST_SHOTS };
        parts.push(pictures(&kept[..shown.min(kept.len())], cx));
    }
    let machine = view.test_machine().map(|(_, name)| name);
    let coming = match view.bring_test(run, &kept, cx) {
        Some(Bringing::Now) => Some("testRun.bringing"),
        Some(Bringing::Away) => Some("testRun.filesAway"),
        _ => None,
    };
    if let (Some(key), Some(machine)) = (coming, &machine) {
        let text = cx.t_with(key, &Args::default().with("machine", machine.clone()));
        parts.push(
            div()
                .debug_selector(|| "test-run-files".into())
                .px(px(15.0))
                .pb(px(11.0))
                .child(quiet(text, cx))
                .into_any_element(),
        );
    }
    // Nothing of them was tried when there was no deploy to open.
    if !no_deploy {
        parts.extend(run.flows.iter().map(|flow| flow_row(flow, cx)));
    }
    let mut about = Vec::new();
    if !run.not_tested.is_empty() {
        about.push(cx.t_with(
            "testRun.notTested",
            &Args::default().with("items", run.not_tested.join("; ")),
        ));
    }
    if !run.browser.is_empty() && !no_deploy {
        let args = Args::default().with("name", run.browser.clone());
        about.push(match &machine {
            Some(machine) => {
                cx.t_with("testRun.browserOn", &args.with("machine", machine.clone()))
            }
            None => cx.t_with("testRun.browser", &args),
        });
    }
    if run.video.state == TestVideoState::Failed {
        about.push(cx.t("testRun.noVideo"));
    }
    if run.outdated {
        about.push(cx.t("testRun.outdated"));
    }
    if !about.is_empty() {
        parts.push(
            div()
                .debug_selector(|| "test-run-about".into())
                .flex()
                .flex_col()
                .gap(px(3.0))
                .px(px(15.0))
                .py(px(9.0))
                .border_t_1()
                .border_color(cx.theme().colors.border)
                .children(about.into_iter().map(|line| quiet(line, cx)))
                .into_any_element(),
        );
    }
    let latest = view.data.as_ref().is_some_and(|data| {
        data.rows
            .iter()
            .rev()
            .find_map(|row| row.test_run.as_ref())
            .is_some_and(|last| last.id == run.id)
    });
    let sending = view.proofs.is_sending(&run.id);
    let proof = proof_parts(view, run, latest, cx);
    parts.extend(proof.row);
    let mut items = proof.buttons;
    if kept.len() > FIRST_SHOTS {
        let toggle = toggle.clone();
        items.push(
            Button::new("test-run-shots-all")
                .variant(ButtonVariant::Outline)
                .size(ButtonSize::Sm)
                .on_click(cx.listener(move |view, _, _, cx| view.toggle(toggle.clone(), cx)))
                .child(cx.t(if all {
                    "testRun.hideShots"
                } else {
                    "testRun.shots"
                }))
                .into_any_element(),
        );
    }
    if !run.deploy.link.is_empty() && no_deploy {
        let link = run.deploy.link.clone();
        items.push(
            Button::new("test-run-deploy-open")
                .variant(ButtonVariant::Outline)
                .size(ButtonSize::Sm)
                .on_click(move |_, _, cx| cx.open_url(&link))
                .child(cx.t("testRun.deployOpen"))
                .into_any_element(),
        );
    }
    let running = view.data.as_ref().is_some_and(|data| data.running);
    if !running {
        let again = run.clone();
        items.push(
            Button::new("test-run-again")
                .variant(if proof.again_first {
                    ButtonVariant::Default
                } else {
                    ButtonVariant::Outline
                })
                .size(ButtonSize::Sm)
                .disabled(sending)
                .on_click(cx.listener(move |view, _, _, cx| view.test_again(&again, cx)))
                .child(cx.t(if no_deploy {
                    "testRun.tryAgain"
                } else {
                    "testRun.again"
                }))
                .into_any_element(),
        );
    } else if latest && run.phase == TestRunPhase::Failed && run.attempt <= MAX_RETRIES {
        items.push(quiet(
            cx.t_with(
                "testRun.fixing",
                &Args::default()
                    .with("count", run.attempt.max(1).to_string())
                    .with("total", MAX_RETRIES.to_string()),
            ),
            cx,
        ));
    }
    if !items.is_empty() {
        parts.push(footer(items, cx));
    }
}
