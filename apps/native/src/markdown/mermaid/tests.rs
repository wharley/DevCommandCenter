use gpui::{
    Modifiers, Render, TestAppContext, VisualTestContext, Window, WindowAppearance, div, prelude::*,
};

use super::{Failure, Palette, png};
use crate::markdown::{MarkdownStyle, parse, render_markdown};
use crate::theme::{Theme, ThemePreference};

const FLOW: &str = "flowchart LR\n  A[Pedido] --> B{Tem worktree?}\n  B -- sim --> C[Agente edita]\n  B -- não --> D[Cria worktree]\n  D --> C";
const SEQUENCE: &str = "sequenceDiagram\n  participant App\n  participant Agente\n  App->>Agente: turno\n  Agente-->>App: eventos";

fn palette(dark: bool) -> Palette {
    let (text, fill, border, line, ground) = if dark {
        ("#fafafa", "#262626", "#3f3f3f", "#a1a1a1", "#171717")
    } else {
        ("#0a0a0a", "#f5f5f5", "#d4d4d4", "#737373", "#ffffff")
    };
    Palette {
        dark,
        text: text.into(),
        fill: fill.into(),
        border: border.into(),
        line: line.into(),
        ground: ground.into(),
    }
}

#[test]
fn common_diagrams_draw_in_both_themes() {
    for source in [
        FLOW,
        SEQUENCE,
        "pie title Turnos\n  \"Claude\" : 42\n  \"Codex\" : 30",
    ] {
        for dark in [false, true] {
            let bytes = png(source, &palette(dark), 2.0)
                .unwrap_or_else(|failure| panic!("{source:?} dark={dark}: {failure:?}"));
            assert!(bytes.starts_with(b"\x89PNG"), "{source:?}");
        }
    }
}

#[test]
fn a_broken_source_names_its_line() {
    let failure = png("flowchart LR\n  A --> B\n  B -->", &palette(false), 1.0)
        .expect_err("it does not parse");
    match failure {
        Failure::Syntax { line, detail } => {
            assert_eq!(line, Some(3), "{detail}");
            assert!(!detail.is_empty());
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_source_past_the_limits_stays_code() {
    let long = format!("flowchart LR\n{}", "  A --> B\n".repeat(600));
    assert_eq!(
        png(&long, &palette(false), 1.0).err(),
        Some(Failure::TooLarge)
    );
    let fan = format!(
        "flowchart LR\n  {} --> {}",
        (0..40)
            .map(|n| format!("A{n}"))
            .collect::<Vec<_>>()
            .join(" & "),
        (0..40)
            .map(|n| format!("B{n}"))
            .collect::<Vec<_>>()
            .join(" & ")
    );
    assert_eq!(
        png(&fan, &palette(false), 1.0).err(),
        Some(Failure::TooLarge)
    );
}

struct Reply {
    markdown: String,
    streaming: bool,
}

impl Render for Reply {
    fn render(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
        div().size_full().child(render_markdown(
            &parse(&self.markdown),
            MarkdownStyle::reply().streaming(self.streaming),
            "reply",
            window,
            cx,
        ))
    }
}

fn reply<'a>(
    markdown: &str,
    streaming: bool,
    cx: &'a mut TestAppContext,
) -> &'a mut VisualTestContext {
    cx.update(|cx| {
        cx.set_global(Theme::new(ThemePreference::Light, WindowAppearance::Light));
        crate::i18n::I18n::init(crate::i18n::Locale::PtBr, cx);
    });
    let markdown = markdown.to_string();
    let (_, cx) = cx.add_window_view(move |_, _| Reply {
        markdown: markdown.clone(),
        streaming,
    });
    cx.run_until_parked();
    cx
}

#[gpui::test]
fn while_the_reply_streams_the_diagram_stays_code(cx: &mut TestAppContext) {
    let cx = reply(&format!("```mermaid\n{FLOW}\n```"), true, cx);
    assert!(cx.debug_bounds("mermaid-code").is_some());
    assert!(cx.debug_bounds("mermaid-later").is_some());
    assert!(cx.debug_bounds("mermaid-picture").is_none());
    assert!(cx.debug_bounds("mermaid-switch-code").is_none());
}

#[gpui::test]
fn a_finished_reply_draws_it_and_the_switch_shows_the_code(cx: &mut TestAppContext) {
    let cx = reply(&format!("```mermaid\n{FLOW}\n```"), false, cx);
    cx.run_until_parked();
    assert!(cx.debug_bounds("mermaid-picture").is_some(), "drawn");
    assert!(cx.debug_bounds("mermaid-later").is_none());
    let code = cx.debug_bounds("mermaid-switch-code").expect("the switch");
    cx.simulate_click(code.center(), Modifiers::none());
    cx.run_until_parked();
    assert!(cx.debug_bounds("mermaid-picture").is_none());
    assert!(cx.debug_bounds("mermaid-code").is_some());
    let diagram = cx
        .debug_bounds("mermaid-switch-diagram")
        .expect("the switch");
    cx.simulate_click(diagram.center(), Modifiers::none());
    cx.run_until_parked();
    assert!(cx.debug_bounds("mermaid-picture").is_some());
}

#[gpui::test]
fn a_broken_diagram_shows_its_code_with_the_line_marked(cx: &mut TestAppContext) {
    let cx = reply(
        "```mermaid\nflowchart LR\n  A --> B\n  B -->\n```",
        false,
        cx,
    );
    cx.run_until_parked();
    assert!(cx.debug_bounds("mermaid-picture").is_none());
    assert!(cx.debug_bounds("mermaid-code").is_some());
    assert!(cx.debug_bounds("mermaid-bad-line").is_some());
    assert!(cx.debug_bounds("mermaid-failure").is_some());
    assert!(cx.debug_bounds("mermaid-switch-code").is_none());
}
