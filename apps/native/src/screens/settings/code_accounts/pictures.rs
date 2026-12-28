//! The screens as the app draws them, next to the mockup:
//! `DCC_CODE_PICTURES=/folder cargo test code_account_pictures -- --ignored`.

use gpui::{AppContext, HeadlessAppContext, WindowAppearance, px, size};
use serde_json::{Value, json};

use super::super::{SectionId, Settings, SettingsState};
use crate::data::code_accounts::{HostCheck, Way, WhoClones};
use crate::data::desktop_api::DesktopApi;
use crate::data::forge_cli::Forge;
use crate::screens::code_accounts::Ask;
use crate::screens::new_task::NewTaskView;
use crate::theme::{Theme, ThemePreference};

const COMPANY: &str = "gitlab.plataforma.empresa-exemplo.com.br";
const LONG: &str = "ana-souza-acme-engenharia-de-plataforma";

fn context(dark: bool) -> HeadlessAppContext {
    let mut cx = HeadlessAppContext::with_platform(
        std::sync::Arc::new(gpui_apple::AppleTextSystem::new()),
        std::sync::Arc::new(crate::assets::Assets),
        gpui_platform::current_headless_renderer,
    );
    cx.update(|cx| {
        cx.set_global(if dark {
            Theme::new(ThemePreference::Dark, WindowAppearance::Dark)
        } else {
            Theme::new(ThemePreference::Light, WindowAppearance::Light)
        });
        crate::i18n::I18n::init(crate::i18n::Locale::PtBr, cx);
        crate::ui::text_input::bind_keys(cx);
    });
    cx
}

fn account(provider: &str, host: &str, login: &str, state: &str, projects: usize) -> Value {
    json!({ "provider": provider, "host": host, "login": login, "state": state,
        "projects": projects, "stays": null })
}

/// This Mac, the machine and what each one answers.
fn desktop(shot: &str) -> u16 {
    let there = |path: &str| -> &'static str {
        Box::leak(format!("/api/v1/machines/m1/proxy/api/v1{path}").into_boxed_str())
    };
    let checked = |host: &str, reaches: bool| {
        json!({ "host": host, "reaches": reaches, "provider": "gitlab", "way": "token",
            "tokenPage": "https://x" })
        .to_string()
    };
    let mine = json!([
        account("github", "github.com", "ana-souza", "connected", 3),
        account("github", "github.com", LONG, "connected", 1),
        account("gitlab", COMPANY, "ana.souza", "connected", 3),
    ]);
    let mut offered = mine.clone();
    let mut renews = account("gitlab", "gitlab.com", "ana.souza", "connected", 2);
    renews["stays"] = json!("renews");
    offered.as_array_mut().unwrap().push(renews);
    let on_machine = if shot == "lista" {
        json!([
            account("github", "github.com", "ana-souza", "connected", 3),
            account("github", "github.com", LONG, "connected", 1),
            account("gitlab", "gitlab.com", "ana.souza", "expired", 2),
        ])
    } else {
        json!([])
    };
    let provider = |id: &str, label: &str| {
        json!({ "id": id, "label": label, "description": "", "models": [],
            "capabilities": { "streaming": true, "mcpSupport": "unsupported", "tools": true,
                "vision": true, "resumable": true, "experimental": false,
                "canBeDelegationTarget": true, "canRequestDelegation": true,
                "supportsReadOnlyDelegation": true, "supportsEditDelegation": true },
            "health": "Healthy", "enabled": true, "stable": true })
    };
    let catalog = json!({ "repositories": [], "workspaces": [], "providers": [
        provider("claude_code", "Claude Code"), provider("codex", "Codex") ] })
    .to_string();
    let carried = |provider: &str, host: &str, login: &str, error: Value| json!({ "provider": provider, "host": host, "login": login, "error": error });
    let mut routes = vec![
        (
            "/api/v1/machines",
            200,
            json!({ "machines": [{ "id": "m1", "name": "VPS Exemplo",
                "fingerprint": "2CCA", "createdAt": "x", "connected": true }],
                "thisComputer": "B514" })
            .to_string(),
        ),
        (
            there("/machine"),
            200,
            json!({ "name": "srv", "platform": "linux", "version": "0.3.27", "home": "/home/dcc" })
                .to_string(),
        ),
        (there("/mobile/catalog?own=1"), 200, catalog.clone()),
        (
            there("/machine/prepare"),
            200,
            json!({ "agents": {}, "programs": { "state": "installed" },
                "git": { "state": "copied", "name": "Ana Souza", "email": "a@x" } })
            .to_string(),
        ),
        (
            "/api/v1/machine/code-accounts",
            200,
            json!({ "accounts": mine, "hosts": [
                { "provider": "github", "host": "github.com", "projects": 4 },
                { "provider": "gitlab", "host": COMPANY, "projects": 3 },
                { "provider": "gitlab", "host": "gitlab.com", "projects": 2 },
            ] })
            .to_string(),
        ),
        (
            there("/machine/code-accounts"),
            200,
            json!({ "accounts": on_machine, "hosts": [] }).to_string(),
        ),
        (
            "/api/v1/machine/code-accounts/check",
            200,
            checked(COMPANY, true),
        ),
        (
            there("/machine/code-accounts/check"),
            200,
            checked(COMPANY, shot == "token"),
        ),
        (
            there("/machine/sign-in"),
            200,
            json!({ "id": "f1", "providerId": "github", "state": "prompt",
                "url": "https://github.com/login/device", "userCode": "AB12-CD34",
                "needsCode": false })
            .to_string(),
        ),
        (
            "/api/v1/machines/m1/code-accounts/carry",
            200,
            json!({ "accounts": offered }).to_string(),
        ),
        (
            "/api/v1/machines/m1/code-accounts/carry",
            200,
            json!({ "accounts": [
                carried("github", "github.com", "ana-souza", Value::Null),
                carried("github", "github.com", LONG, Value::Null),
                carried("gitlab", COMPANY, "ana.souza",
                    json!(format!("Esta máquina não alcança {COMPANY}. Pode ser VPN, túnel ou bloqueio de rede."))),
            ] })
            .to_string(),
        ),
        // Never asked: the desktop stays up.
        ("/nunca", 200, "{}".into()),
    ];
    if shot == "token" {
        for _ in 0..4 {
            routes.push((
                there("/machine/code-accounts/check"),
                200,
                checked(COMPANY, true),
            ));
        }
    }
    for _ in 0..4 {
        routes.push(("/api/v1/mobile/catalog?own=1", 200, catalog.clone()));
    }
    crate::test_support::fake_desktop_routes(routes).0
}

#[test]
#[ignore = "renders with the GPU"]
fn code_account_pictures() {
    let out = std::env::var("DCC_CODE_PICTURES").expect("DCC_CODE_PICTURES");
    let only = std::env::var("DCC_CODE_SHOT").ok();
    for shot in [
        "lista",
        "conferindo",
        "preparar",
        "adicionar",
        "codigo",
        "token",
        "sair",
        "levar",
        "levadas",
    ] {
        if only.as_deref().is_some_and(|only| only != shot) {
            continue;
        }
        for dark in [false, true] {
            let mut cx = context(dark);
            let port = desktop(shot);
            let dir = tempfile::tempdir().unwrap();
            let window = cx
                .open_window(size(px(1240.0), px(860.0)), |window, cx| {
                    let state = SettingsState {
                        theme: ThemePreference::System,
                        locale: crate::i18n::Locale::PtBr,
                        density: crate::theme::Density::Comfortable,
                        workspace: (None, None),
                        default_pick: None,
                        session: Default::default(),
                    };
                    cx.new(|cx| Settings::new(state, Some(SectionId::Account), window, cx))
                })
                .unwrap();
            let m1 = || Some("m1".to_string());
            let step = |cx: &mut HeadlessAppContext,
                        act: &dyn Fn(
                &mut Settings,
                &mut gpui::Window,
                &mut gpui::Context<Settings>,
            )| {
                cx.update_window(window.into(), |_, window, cx| {
                    let settings = window.root::<Settings>().flatten().unwrap();
                    settings.update(cx, |settings, cx| act(settings, window, cx));
                    window.refresh();
                })
                .unwrap();
                cx.run_until_parked();
            };
            step(&mut cx, &|settings, _, cx| {
                settings.set_api(DesktopApi::new(port, "k"), dir.path().into(), cx)
            });
            step(&mut cx, &|settings, _, cx| {
                settings.set_code_accounts_place(m1(), cx)
            });
            step(&mut cx, &|settings, window, cx| match shot {
                "preparar" => settings.load_machine_agents("m1".into(), cx),
                "adicionar" => {
                    let ask = Ask::Any(settings.hosts_in_use());
                    settings.sign_in_to_code(m1(), ask, window, cx)
                }
                "codigo" => settings.sign_in_to_code(
                    m1(),
                    Ask::Host(Forge::Github, "github.com".into()),
                    window,
                    cx,
                ),
                "token" => settings.sign_in_to_code(
                    m1(),
                    Ask::Host(Forge::Gitlab, COMPANY.into()),
                    window,
                    cx,
                ),
                "sair" => settings.ask_sign_out(
                    m1(),
                    serde_json::from_value(account("github", "github.com", LONG, "connected", 1))
                        .unwrap(),
                    cx,
                ),
                "levar" | "levadas" => settings.carry_code_accounts("m1", cx),
                _ => {}
            });
            step(&mut cx, &|settings, window, cx| match shot {
                "preparar" => settings.open_ready_sheet("m1", cx),
                "conferindo" => settings.asking_for_test(m1(), cx),
                "adicionar" => {
                    if let Some(super::Open::SignIn { sheet, .. }) = &settings.code_accounts.open {
                        let check = HostCheck {
                            host: COMPANY.into(),
                            reaches: true,
                            provider: Some(Forge::Gitlab),
                            way: Some(Way::Token),
                            token_page: None,
                        };
                        sheet
                            .clone()
                            .update(cx, |sheet, cx| sheet.company_for_test(check, window, cx));
                    }
                }
                "levar" => {
                    if let Some(super::Open::Carry { sheet, .. }) = &settings.code_accounts.open {
                        sheet
                            .clone()
                            .update(cx, |sheet, _| sheet.refused_for_test(COMPANY));
                    }
                }
                "levadas" => {
                    if let Some(super::Open::Carry { sheet, .. }) = &settings.code_accounts.open {
                        sheet.clone().update(cx, |sheet, cx| sheet.send_chosen(cx));
                    }
                }
                _ => {}
            });
            step(&mut cx, &|_, _, cx| cx.notify());
            save(&mut cx, window.into(), &out, shot, dark);
        }
    }
    for shot in ["tarefa", "tarefa-sem-conta"] {
        if only.as_deref().is_some_and(|only| only != shot) {
            continue;
        }
        for dark in [false, true] {
            let mut cx = context(dark);
            let window = cx
                .open_window(size(px(900.0), px(760.0)), |_, cx| {
                    cx.new(|_| {
                        let mut view = NewTaskView::new();
                        let who = WhoClones {
                            clones: shot == "tarefa",
                            login: Some("ana-souza".into()),
                            provider: Some(Forge::Github),
                            host: "github.com".into(),
                            logins: vec!["ana-souza".into()],
                            reaches: true,
                        };
                        view.clone_note_for_test(who);
                        view
                    })
                })
                .unwrap();
            cx.run_until_parked();
            save(&mut cx, window.into(), &out, shot, dark);
        }
    }
}

fn save(
    cx: &mut HeadlessAppContext,
    window: gpui::AnyWindowHandle,
    out: &str,
    shot: &str,
    dark: bool,
) {
    let theme = if dark { "escuro" } else { "claro" };
    cx.capture_screenshot(window)
        .unwrap()
        .save(format!("{out}/{shot}-{theme}.png"))
        .unwrap();
}
