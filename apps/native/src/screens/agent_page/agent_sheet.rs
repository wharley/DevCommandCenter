//! The agent's sheet (Synara's MateSheet): opened by the gear on its panel,
//! a dialog with the whole form (`editor`) — rows that show a value and
//! open a menu, and Salvar. What takes effect at once — its triggers,
//! routines, what it sends without asking and its memory — sits as rows
//! at the end that open in the same dialog, with a way back.

use gpui::{AnyElement, Context, FontWeight, SharedString, Window, div, prelude::*, px};

use super::AgentPage;
use crate::data::agent_triggers::{AgentTriggers, Trigger};
use crate::data::agents::REVIEWER_PRESET;
use crate::data::routines::Routines;
use crate::i18n::{Args, Translate};
use crate::theme::ActiveTheme;
use crate::ui::{Button, ButtonSize, Dialog, Icon, dialog_footer};

/// The sheet's width (wide, as Synara's) and how far it stays from the
/// window's edges.
const SHEET_WIDTH: f32 = 560.0;
const SHEET_MARGIN: f32 = 64.0;

/// What the sheet shows: the form, or one of the rows at its end.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum SheetView {
    #[default]
    Form,
    Triggers,
    Routines,
    AutoSend,
    Memory,
}

impl SheetView {
    fn title_key(self) -> &'static str {
        match self {
            Self::Form => "",
            Self::Triggers => "agents.triggers.title",
            Self::Routines => "agents.routines.title",
            Self::AutoSend => "agents.autoSend.title",
            Self::Memory => "agents.memory.title",
        }
    }
}

/// A row at the end of the form: what it opens, its name and its value.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SheetMore {
    pub(crate) view: SheetView,
    pub(crate) label: SharedString,
    pub(crate) value: SharedString,
}

impl AgentPage {
    /// The gear: the sheet on the agent's form.
    pub(crate) fn open_sheet(
        &mut self,
        agent_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_sheet_on(agent_id, SheetView::Form, window, cx);
    }

    /// The sheet open on `view` (a trigger or a routine clicked on the panel).
    pub(crate) fn open_sheet_on(
        &mut self,
        agent_id: String,
        view: SheetView,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(data) = self.sidebar.read(cx).agent_page(&agent_id) else {
            return;
        };
        // What the live rows read (routines, memory) follows the agent.
        if self.agent_id != agent_id {
            self.agent_id = agent_id.clone();
            self.routine_form = None;
        }
        if let Some(memory) = &self.memory {
            memory.update(cx, |memory, cx| memory.show(&agent_id, cx));
        }
        self.sheet_view = view;
        self.edit(data.agent, window, cx);
    }

    pub(crate) fn set_sheet_view(&mut self, view: SheetView, cx: &mut Context<Self>) {
        self.sheet_view = view;
        cx.notify();
    }

    fn close_sheet(&mut self, cx: &mut Context<Self>) {
        self.editor = None;
        self.sheet_view = SheetView::Form;
        cx.notify();
    }

    /// The rows at the end of the form, with what they hold now.
    fn sheet_more(
        &mut self,
        data: &crate::screens::sidebar::AgentPageData,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<SheetMore> {
        let agent = &data.agent;
        let reviewer = agent.preset.as_deref() == Some(REVIEWER_PRESET);
        let on = cx
            .try_global::<AgentTriggers>()
            .map(|triggers| {
                Trigger::ALL
                    .into_iter()
                    .filter(|trigger| reviewer || !trigger.reviewer_only())
                    .filter(|trigger| triggers.is_on(&agent.id, *trigger))
                    .count()
            })
            .unwrap_or(0);
        let routines = cx
            .try_global::<Routines>()
            .map(|routines| {
                routines
                    .of(&agent.id)
                    .filter(|routine| !routine.proposed)
                    .count()
            })
            .unwrap_or(0);
        let count = |key: &str, n: usize, none: &str| {
            if n == 0 {
                cx.t(none)
            } else {
                cx.t_with(key, &Args::count(n as i64))
            }
        };
        let mut more = vec![
            SheetMore {
                view: SheetView::Triggers,
                label: cx.t("agents.triggers.title"),
                value: count("agents.sheet.on", on, "agents.sheet.off"),
            },
            SheetMore {
                view: SheetView::Routines,
                label: cx.t("agents.routines.title"),
                value: count("agents.sheet.routines", routines, "agents.sheet.none"),
            },
        ];
        if self.auto_send_card(data, window, cx).is_some() {
            more.push(SheetMore {
                view: SheetView::AutoSend,
                label: cx.t("agents.autoSend.title"),
                value: SharedString::default(),
            });
        }
        more.push(SheetMore {
            view: SheetView::Memory,
            label: cx.t("agents.memory.title"),
            value: SharedString::default(),
        });
        more
    }

    /// One of the rows at the end, open in the sheet.
    fn sheet_sub(
        &mut self,
        view: SheetView,
        data: &crate::screens::sidebar::AgentPageData,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = cx.theme().colors.clone();
        let body = match view {
            SheetView::Triggers => self.triggers_card(data, cx),
            SheetView::Routines => Some(self.routines_card(cx)),
            SheetView::AutoSend => self.auto_send_card(data, window, cx),
            SheetView::Memory => Some(self.memory_card(window, cx)),
            SheetView::Form => None,
        };
        let done = cx.listener(|page, _, _, cx| page.close_sheet(cx));
        div()
            .debug_selector(|| "agent-sheet-sub".into())
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap(px(12.0))
            .child(
                div()
                    .id("agent-sheet-back")
                    .debug_selector(|| "agent-sheet-back".into())
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .pr(px(28.0))
                    .cursor_pointer()
                    .text_size(px(15.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(colors.foreground)
                    .on_click(
                        cx.listener(|page, _, _, cx| page.set_sheet_view(SheetView::Form, cx)),
                    )
                    .child(
                        Icon::new("chevron-left")
                            .size(16.0)
                            .color(colors.muted_foreground),
                    )
                    .child(cx.t(view.title_key())),
            )
            .child(
                div()
                    .id("agent-sheet-sub-body")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .children(body),
            )
            .child(dialog_footer(
                [Button::new("agent-sheet-done")
                    .size(ButtonSize::Default)
                    .on_click(done)
                    .child(cx.t("agents.sheet.done"))
                    .into_any_element()],
                cx,
            ))
            .into_any_element()
    }

    /// The sheet, while its agent is being changed.
    pub(super) fn agent_sheet(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let editor = self.editor.as_ref().map(|(editor, _)| editor.clone())?;
        if editor.read(cx).is_new() {
            return None;
        }
        let id = editor.read(cx).agent.id.clone();
        let data = self.sidebar.read(cx).agent_page(&id)?;
        let more = self.sheet_more(&data, window, cx);
        editor.update(cx, |editor, _| {
            if editor.more != more {
                editor.more = more;
            }
        });
        let content = match self.sheet_view {
            SheetView::Form => editor.into_any_element(),
            view => self.sheet_sub(view, &data, window, cx),
        };
        let page = cx.entity().downgrade();
        let height = f32::from(window.viewport_size().height) - SHEET_MARGIN;
        Some(
            Dialog::new("agent-sheet", move |_, cx| {
                let _ = page.update(cx, |page, cx| page.close_sheet(cx));
            })
            .max_width(SHEET_WIDTH)
            .max_height(height)
            .child(content)
            .into_any_element(),
        )
    }
}
