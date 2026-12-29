//! The audio's row in "Preparar a VPS" (`docs/mockups/
//! audio-na-maquina.html`, local), under the agents in "A VPS fez sozinha".

use crate::i18n::say;
use gpui::{AnyElement, Context, div, prelude::*};

use super::super::Settings;
use super::machine_ready::{Check, item};
use crate::data::machine_audio::AudioStep;
use crate::data::machine_prepare::Extras;
use crate::ui::{Button, ButtonSize, ButtonVariant};

impl Settings {
    pub(super) fn audio_item(
        &self,
        machine_id: &str,
        machine: &str,
        step: &AudioStep,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mark = match step {
            AudioStep::Installed => Check::Done,
            AudioStep::Waiting | AudioStep::Installing { .. } => {
                Check::Running("machine-ready-audio-running".into())
            }
            AudioStep::Missing | AudioStep::Failed { .. } => Check::Todo,
        };
        let button = match step {
            AudioStep::Missing => Some((ButtonVariant::Outline, say("machines.common.install"))),
            AudioStep::Failed { .. } => Some((ButtonVariant::Ghost, say("machines.common.retry"))),
            _ => None,
        };
        let button = button.map(|(variant, label)| {
            let id = machine_id.to_string();
            Button::new("machine-ready-audio")
                .variant(variant)
                .size(ButtonSize::Xs)
                .text_size(11.5)
                .on_click(cx.listener(move |settings, _, _, cx| {
                    settings.ask_prepare(
                        &id,
                        Vec::new(),
                        None,
                        Extras {
                            audio: true,
                            ..Extras::default()
                        },
                        cx,
                    )
                }))
                .child(label)
                .into_any_element()
        });
        let (title, detail) = step.words(machine);
        div()
            .debug_selector(|| "machine-ready-audio-row".into())
            .child(item(mark, title.into(), detail, button, cx))
            .into_any_element()
    }
}
