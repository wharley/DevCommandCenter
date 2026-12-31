//! The Skills page drawn by Metal, saved to look at:
//! `DCC_SKILLS_PICTURE=/tmp/skills cargo test skills_picture -- --ignored`
//! writes `/tmp/skills-<theme>-<width>-<what>.png`.

use std::sync::Arc;

use dcc_core::domain::project_rules::ProjectRule;
use dcc_infra::skills::SkillRecord;
use gpui::{AppContext, WindowAppearance, px, size};

use super::testing::Kind;
use super::{Section, Skills};
use crate::data::test_copies::{CopyKind, TestCopies};
use crate::data::skill_places::{SkillPlaces, SkillProject, SkillTask};
use crate::theme::{Theme, ThemePreference};

fn checkout() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_string_lossy().into_owned();
    for (name, description, agents) in [
        (
            "review-pr",
            "Revisa um pull request antes de pedir revisão a alguém.",
            vec!["claude", "codex"],
        ),
        (
            "atualizar-traducoes-do-aplicativo-e-do-site",
            "Confere as chaves que faltam em cada idioma e propõe o texto.",
            vec!["claude", "codex", "gemini", "cursor", "grok"],
        ),
    ] {
        let skill = SkillRecord {
            name: name.into(),
            description: description.into(),
            body: "## Passos\n1. Leia o diff inteiro.\n2. Liste só o que impede a entrega.".into(),
            target_agents: agents.into_iter().map(str::to_string).collect(),
            disable_model_invocation: false,
            scope: "project".into(),
            source_url: None,
        };
        dcc_infra::skills::save_skill(&root, skill).unwrap();
    }
    let rule = ProjectRule {
        title: "Checkout nunca trava a venda".into(),
        body: "Se a API de parcelas falhar, mostrar 1x à vista.".into(),
        paths: vec!["src/checkout/**".into()],
        requires_changed: vec!["*.test.*".into()],
        ..Default::default()
    };
    dcc_infra::project_rules::save_rule(&root, rule).unwrap();
    dir
}

/// How a shop is tested, with names as long as real ones get.
fn write_testing(root: &str, file: &str) {
    let text = r#"# How to test this project

## Environment: Local

- start: yarn workspace @loja/checkout-integracao-trevofy dev --host
- port: 3000
- type: test

## Environment: Homologação da integração Trevofy com o checkout novo

- url: https://homologacao.checkout-integracao-trevofy-v2.loja-exemplo.com/carrinho
- type: test

## Environment: Preview do repositório

- github-deploy: Preview – checkout-integracao-trevofy-v2
- type: test

## Environment: Produção

- url: https://loja-exemplo.com
- type: production

## Account: Lojista de teste

## Flow: Comprar com cartão em até 12 parcelas sem juros usando cupom

- where: Local
- when-changed: src/checkout/**, src/payments/**

1. Colocar um produto no carrinho e aplicar o cupom
2. Pagar com o cartão de teste em 3 parcelas, conferindo que o valor de cada parcela bate com o total do pedido
3. Ver o pedido como “Pago”

## Flow: Entrar na conta

1. Abrir a página de entrada
2. Entrar com a conta de teste

## Never

- Usar cartão real
- Mandar e-mail para cliente
"#;
    let folder = std::path::Path::new(root).join(".devcommandcenter");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join(file), text).unwrap();
}

/// A machine in each state, one with a long name.
fn copies(name: &str) -> TestCopies {
    let machine = |id: &str, machine: &str, online: bool, old: bool, copy: &str| {
        let kept = serde_json::json!({ name: copy });
        serde_json::json!({
            "id": id, "name": machine, "online": online, "old": old,
            "accounts": kept, "environments": kept,
        })
    };
    serde_json::from_value(serde_json::json!({
        "accounts": [],
        "machines": [
            machine("m-1", "VPS Hostinger", true, false, "none"),
            machine("m-2", "Servidor de homologação da equipe de integrações", true, false, "changed"),
            machine("m-3", "Reserva", true, false, "sent"),
            machine("m-4", "Mac mini do escritório", false, false, "sent"),
            machine("m-5", "Servidor antigo", true, true, "none"),
        ],
    }))
    .unwrap()
}

#[test]
#[ignore = "renders with the GPU"]
fn skills_picture() {
    let out = std::env::var("DCC_SKILLS_PICTURE").expect("DCC_SKILLS_PICTURE");
    let mut cx = gpui::HeadlessAppContext::with_platform(
        Arc::new(gpui_apple::AppleTextSystem::new()),
        Arc::new(crate::assets::Assets),
        gpui_platform::current_headless_renderer,
    );
    cx.update(|cx| crate::i18n::I18n::init(crate::i18n::Locale::PtBr, cx));
    let dir = checkout();
    let root = dir.path().to_string_lossy().into_owned();
    for (theme, appearance, name) in [
        (ThemePreference::Light, WindowAppearance::Light, "light"),
        (ThemePreference::Dark, WindowAppearance::Dark, "dark"),
    ] {
        cx.update(|cx| cx.set_global(Theme::new(theme, appearance)));
        for (width, what) in [
            (1130.0, "skill"),
            (770.0, "form"),
            (1130.0, "read"),
            (770.0, "import"),
            (1130.0, "rules"),
            (770.0, "rule-form"),
            (1130.0, "rule-new"),
            (1130.0, "detected"),
            (1130.0, "catalog"),
            (1130.0, "testing-empty"),
            (1130.0, "testing-flow"),
            (770.0, "testing-flow"),
            (1130.0, "testing-environment"),
            (1130.0, "testing-never"),
            (1130.0, "testing-draft"),
            (1130.0, "testing-account"),
            (1130.0, "testing-account-form"),
            (1130.0, "testing-copies"),
            (770.0, "testing-copies"),
            (1130.0, "testing-copies-send"),
            (770.0, "testing-deploy-send"),
            (770.0, "testing-account-form"),
            (770.0, "testing-flow-form"),
            (1130.0, "testing-site-form"),
            (1130.0, "testing-deploy"),
            (1130.0, "testing-deploy-form"),
            (770.0, "testing-deploy-form"),
        ] {
            let project = "integracao-trevofy-checkout-v2-homologacao";
            let task = SkillTask {
                id: "t-1".into(),
                task: "t-1".into(),
                name: "Corrigir parcelas no checkout com cupom aplicado".into(),
                project: root.clone(),
                checkout: root.clone(),
                machine: Some("VPS Hostinger".into()),
            };
            let places = SkillPlaces {
                projects: vec![SkillProject {
                    root: root.clone(),
                    name: project.into(),
                }],
                tasks: if what == "read" { vec![] } else { vec![task] },
            };
            let _ = std::fs::remove_file(dir.path().join(".devcommandcenter/testing.draft.md"));
            match what {
                "testing-empty" => {
                    let _ = std::fs::remove_file(dir.path().join(".devcommandcenter/testing.md"));
                }
                "testing-draft" => write_testing(&root, "testing.draft.md"),
                _ if what.starts_with("testing") => write_testing(&root, "testing.md"),
                _ => {}
            }
            let window = cx
                .open_window(size(px(width), px(if matches!(what, "testing-account-form" | "testing-deploy-form" | "testing-copies" | "testing-deploy-send") { 940.0 } else { 700.0 })), |window, cx| {
                    let skills = cx.new(|cx| Skills::new(window, cx));
                    skills.update(cx, |skills, cx| {
                        skills.set_places(places, cx);
                        skills.enter(Some("t-1".into()), cx);
                        skills.section = match what {
                            "rules" | "rule-form" | "rule-new" => Section::Rules,
                            "detected" => Section::Detected,
                            "catalog" => Section::Catalog,
                            what if what.starts_with("testing") => Section::Testing,
                            _ => Section::Library,
                        };
                    });
                    skills
                })
                .unwrap();
            cx.run_until_parked();
            cx.update(|cx| {
                window.update(cx, |skills, window, cx| match what {
                    "testing-account" | "testing-account-form" | "testing-copies" | "testing-copies-send" => {
                        skills.accounts = vec![dcc_infra::test_accounts::AccountSummary {
                            name: "Lojista de teste".into(),
                            kept: true,
                            login: "teste-da-integracao-trevofy@loja-exemplo.com".into(),
                            has_totp: true,
                            sites: vec![
                                "http://localhost:3000".into(),
                                "https://homologacao.checkout-integracao-trevofy-v2.loja-exemplo.com".into(),
                            ],
                        }];
                        if what.starts_with("testing-copies") {
                            let asking = (what == "testing-copies-send")
                                .then_some((CopyKind::Account, "Lojista de teste"));
                            skills.show_copies(copies("Lojista de teste"), asking);
                        }
                        if what != "testing-account-form" {
                            skills.picked =
                                Some(super::testing::account_key("Lojista de teste"));
                            cx.notify();
                        } else {
                            skills.open_testing(Kind::Account, "Lojista de teste", window, cx)
                        }
                    }
                    "testing-deploy" | "testing-deploy-form" | "testing-deploy-send" => {
                        const NAME: &str = "Preview do repositório";
                        skills.environments =
                            vec![dcc_infra::test_environments::EnvironmentSummary {
                                name: NAME.into(),
                                header: "x-vercel-protection-bypass".into(),
                                unasked: true,
                            }];
                        if what == "testing-deploy-send" {
                            let asking = Some((CopyKind::Environment, NAME));
                            skills.show_copies(copies(NAME), asking);
                        }
                        if what != "testing-deploy-form" {
                            skills.picked = Some(super::testing::environment_key(NAME));
                            cx.notify();
                        } else {
                            skills.open_testing(Kind::Environment, NAME, window, cx)
                        }
                    }
                    "form" => skills.open_edit(skills.skills[0].clone(), window, cx),
                    "rule-form" => skills.open_rule(skills.rules[0].clone(), window, cx),
                    "rule-new" => skills.open_rule(ProjectRule::default(), window, cx),
                    "import" => skills.toggle_import(cx),
                    "testing-flow" => {
                        skills.picked = Some(super::testing::flow_key(
                            "Comprar com cartão em até 12 parcelas sem juros usando cupom",
                        ));
                        cx.notify();
                    }
                    "testing-never" => {
                        skills.picked = Some(super::testing::NEVER.into());
                        cx.notify();
                    }
                    "testing-flow-form" => skills.open_testing(
                        Kind::Flow,
                        "Comprar com cartão em até 12 parcelas sem juros usando cupom",
                        window,
                        cx,
                    ),
                    "testing-site-form" => {
                        skills.open_testing(Kind::Environment, "Produção", window, cx)
                    }
                    _ => {}
                })
            })
            .unwrap();
            cx.run_until_parked();
            let picture = cx.capture_screenshot(window.into()).unwrap();
            picture
                .save(format!("{out}-{name}-{width}-{what}.png"))
                .unwrap();
        }
    }
}
