//! The notes' page drawn by Metal, saved to look at:
//! `DCC_NOTES_PICTURE=/tmp/notes cargo test notes_picture -- --ignored`
//! writes `/tmp/notes-<theme>-<width>.png` and the empty page.

use std::sync::Arc;

use gpui::{AppContext, WindowAppearance, px, size};

use super::{NoteProject, NotesPage, NotesScope, NotesWorkspace};
use crate::data::notes::{CreateProjectNote, NotePatch, test_store};
use crate::theme::{Theme, ThemePreference};

#[test]
#[ignore = "renders with the GPU"]
fn notes_picture() {
    let out = std::env::var("DCC_NOTES_PICTURE").expect("DCC_NOTES_PICTURE");
    let mut cx = gpui::HeadlessAppContext::with_platform(
        Arc::new(gpui_apple::AppleTextSystem::new()),
        Arc::new(crate::assets::Assets),
        gpui_platform::current_headless_renderer,
    );
    cx.update(|cx| crate::i18n::I18n::init(crate::i18n::Locale::PtBr, cx));
    let long = "Corrigir parcelas no checkout com cupom aplicado e frete grátis";
    let notes = [
        (
            "p-2",
            "integracao-trevofy-checkout-v2-homologacao",
            "Revisar o texto de erro do checkout quando o cartão é recusado duas vezes",
            "A mensagem não diz o que fazer.",
            long,
            "violet",
        ),
        ("p-1", "DevCommandCenter", "", "", "", "sky"),
        (
            "p-1",
            "DevCommandCenter",
            "Avisar quando a VPS ficar sem espaço",
            "Hoje só descobrimos quando o build falha. Ver se dá para mostrar o espaço livre na página Máquinas e avisar antes de encher.\n\nComeçar pelo limite de 10 GB livres.",
            "Limpeza de disco da VPS",
            "amber",
        ),
    ];
    for (theme, appearance, name) in [
        (ThemePreference::Light, WindowAppearance::Light, "light"),
        (ThemePreference::Dark, WindowAppearance::Dark, "dark"),
    ] {
        cx.update(|cx| cx.set_global(Theme::new(theme, appearance)));
        for (width, filled) in [(1130.0, true), (770.0, true), (1130.0, false)] {
            let dir = tempfile::tempdir().unwrap();
            let store = cx.update(|cx| test_store(dir.path(), cx));
            cx.run_until_parked();
            if filled {
                for (project, project_name, title, content, task, color) in notes {
                    let input = CreateProjectNote {
                        project_id: project.into(),
                        project_name: project_name.into(),
                        title: title.into(),
                        content: content.into(),
                        context_snapshot: if color == "amber" {
                            "O build parou com No space left on device.".into()
                        } else {
                            String::new()
                        },
                        source_session_id: None,
                        source_workspace_id: None,
                        source_task_title: task.into(),
                    };
                    cx.update(|cx| store.update(cx, |store, cx| store.create(input, cx).detach()));
                    cx.run_until_parked();
                    cx.update(|cx| {
                        store.update(cx, |store, cx| {
                            let id = store.notes[0].id.clone();
                            let patch = NotePatch {
                                color: Some(color.into()),
                                pinned: Some(color == "amber"),
                                ..Default::default()
                            };
                            store.edit_now(&id, patch, cx);
                        })
                    });
                    cx.run_until_parked();
                }
            }
            let window = cx
                .open_window(size(px(width), px(700.0)), |window, cx| {
                    let notes = cx.new(|cx| NotesWorkspace::new(store.clone(), window, cx));
                    notes.update(cx, |notes, cx| {
                        let scope = NotesScope {
                            project_id: "p-1".into(),
                            project_name: "DevCommandCenter".into(),
                            workspace_id: Some("w-1".into()),
                            ..Default::default()
                        };
                        let project = NoteProject {
                            id: "p-1".into(),
                            name: "DevCommandCenter".into(),
                        };
                        notes.set_context(Some(scope), vec![project], cx);
                        notes.enter_page(cx);
                        notes.set_project_filter(None, cx);
                    });
                    cx.new(|cx| NotesPage::new(notes, cx))
                })
                .unwrap();
            cx.run_until_parked();
            let picture = cx.capture_screenshot(window.into()).unwrap();
            let kind = if filled { "" } else { "-empty" };
            picture
                .save(format!("{out}-{name}-{width}{kind}.png"))
                .unwrap();
        }
    }
}
