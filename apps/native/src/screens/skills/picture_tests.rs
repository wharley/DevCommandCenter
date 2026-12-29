//! The Skills page drawn by Metal, saved to look at:
//! `DCC_SKILLS_PICTURE=/tmp/skills cargo test skills_picture -- --ignored`
//! writes `/tmp/skills-<theme>-<width>-<what>.png`.

use std::sync::Arc;

use dcc_core::domain::project_rules::ProjectRule;
use dcc_infra::skills::SkillRecord;
use gpui::{AppContext, WindowAppearance, px, size};

use super::{Section, Skills};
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
            let window = cx
                .open_window(size(px(width), px(700.0)), |window, cx| {
                    let skills = cx.new(|cx| Skills::new(window, cx));
                    skills.update(cx, |skills, cx| {
                        skills.set_places(places, cx);
                        skills.enter(Some("t-1".into()), cx);
                        skills.section = match what {
                            "rules" | "rule-form" | "rule-new" => Section::Rules,
                            "detected" => Section::Detected,
                            "catalog" => Section::Catalog,
                            _ => Section::Library,
                        };
                    });
                    skills
                })
                .unwrap();
            cx.run_until_parked();
            cx.update(|cx| {
                window.update(cx, |skills, window, cx| match what {
                    "form" => skills.open_edit(skills.skills[0].clone(), window, cx),
                    "rule-form" => skills.open_rule(skills.rules[0].clone(), window, cx),
                    "rule-new" => skills.open_rule(ProjectRule::default(), window, cx),
                    "import" => skills.toggle_import(cx),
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
