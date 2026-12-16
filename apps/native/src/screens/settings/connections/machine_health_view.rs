//! The health on a machine's page, as the rail mockup draws it (screen 2):
//! Processador, Memória and Disco with their bars, the disk's warning, and
//! "Rodando agora" with each task's memory and "Parar".

use gpui::{AnyElement, Context, FontWeight, Hsla, SharedString, div, prelude::*, px};

use super::super::Settings;
use super::machine_health::HealthRead;
use super::view::card;
use crate::data::machine_health::{Level, MachineHealth, size};
use crate::theme::{ActiveTheme, StateTone};
use crate::ui::{Button, ButtonSize, ButtonVariant, spinner};

/// "ligada há 15 dias"
pub(in crate::screens::settings) fn uptime(secs: u64) -> Option<String> {
    let hours = secs / 3600;
    match (hours, hours / 24) {
        (0, _) => None,
        (1, _) => Some("ligada há 1 hora".into()),
        (hours, 0) => Some(format!("ligada há {hours} horas")),
        (_, 1) => Some("ligada há 1 dia".into()),
        (_, days) => Some(format!("ligada há {days} dias")),
    }
}

/// The list's line: "3 tarefas rodando · 41%", "memória 86%".
pub(in crate::screens::settings) fn list_line(health: &MachineHealth) -> Option<String> {
    let percent = health.memory_percent()?;
    Some(match health.running() {
        0 => format!("memória {percent}%"),
        1 => format!("1 tarefa rodando · {percent}%"),
        running => format!("{running} tarefas rodando · {percent}%"),
    })
}

impl Settings {
    /// The health of `key` (`THIS_MAC` or a machine's id), under its title.
    pub(super) fn health_section(&self, key: &str, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors.clone();
        let note = |text: String| {
            div()
                .text_size(px(12.5))
                .text_color(colors.muted_foreground)
                .child(text)
                .into_any_element()
        };
        let health = match self.connections.machines.health.read.get(key) {
            None => {
                return div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .text_size(px(12.5))
                    .text_color(colors.muted_foreground)
                    .child(spinner("machine-health-reading", 14.0))
                    .child("Lendo a saúde da máquina…")
                    .into_any_element();
            }
            Some(HealthRead::Failed(error)) => {
                return note(if error.contains("404") || error.contains("not found") {
                    "O DCC desta máquina ainda não mostra a saúde dela. Atualize o DCC lá.".into()
                } else {
                    format!("Não deu para ler a saúde da máquina ({error}).")
                });
            }
            Some(HealthRead::Read(health)) => health.clone(),
        };
        let cpu = health
            .cpu_percent
            .map_or("—".into(), |cpu| format!("{cpu:.0}%"));
        let share = |used: u64, total: u64| {
            if total == 0 {
                0.0
            } else {
                used as f32 / total as f32
            }
        };
        let disk_used = health.disk_total.saturating_sub(health.disk_free);
        let tiles = div()
            .debug_selector(|| "machine-health".into())
            .flex()
            .gap(px(12.0))
            .child(self.health_tile(
                "Processador",
                cpu,
                format!("de {} núcleos", health.cores),
                health.cpu_percent.unwrap_or(0.0) as f32 / 100.0,
                Level::None,
                cx,
            ))
            .child(self.health_tile(
                "Memória",
                size(health.memory_used),
                format!("de {}", size(health.memory_total)),
                share(health.memory_used, health.memory_total),
                health.memory_level,
                cx,
            ))
            .child(self.health_tile(
                "Disco",
                size(disk_used),
                format!("de {}", size(health.disk_total)),
                share(disk_used, health.disk_total),
                health.disk_level,
                cx,
            ));
        let warning = match (health.memory_level, health.disk_level) {
            (_, Level::Severe | Level::Elevated) => Some(format!(
                "Disco quase cheio: os agentes falham quando ele enche. Restam {}.",
                size(health.disk_free)
            )),
            (Level::Severe | Level::Elevated, _) => Some(
                "Pouca memória: os agentes esperam e podem cair. Parar a tarefa maior ajuda as \
                 outras."
                    .into(),
            ),
            _ => None,
        }
        .map(|text| {
            div()
                .debug_selector(|| "machine-health-warning".into())
                .px(px(12.0))
                .py(px(9.0))
                .rounded(px(10.0))
                .bg(StateTone::Waiting.text(cx.theme()).opacity(0.10))
                .text_size(px(12.5))
                .text_color(colors.foreground)
                .child(format!("⚠ {text}"))
        });
        div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(tiles)
            .children(warning)
            .child(self.running_now(key, &health, cx))
            .into_any_element()
    }

    fn health_tile(
        &self,
        label: &'static str,
        value: String,
        of: String,
        share: f32,
        level: Level,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let colors = &theme.colors;
        let fill: Hsla = match level {
            Level::Severe => colors.destructive,
            Level::Elevated => StateTone::Waiting.text(&theme),
            Level::None => StateTone::Done.text(&theme),
        };
        card(cx)
            .flex_1()
            .px(px(14.0))
            .py(px(12.0))
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(
                div()
                    .text_size(px(11.5))
                    .text_color(colors.muted_foreground)
                    .child(label),
            )
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .gap(px(5.0))
                    .child(
                        div()
                            .text_size(px(17.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(colors.foreground)
                            .child(value),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(colors.muted_foreground)
                            .child(of),
                    ),
            )
            .child(
                div().h(px(4.0)).rounded_full().bg(colors.muted).child(
                    div()
                        .h_full()
                        .rounded_full()
                        .bg(fill)
                        .w(gpui::relative(share.clamp(0.0, 1.0))),
                ),
            )
            .into_any_element()
    }

    fn running_now(&self, key: &str, health: &MachineHealth, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors.clone();
        let stopping = self.connections.machines.health.stopping.clone();
        let rows: Vec<AnyElement> = health
            .tasks
            .iter()
            .map(|task| {
                let target = task.clone();
                let key = key.to_string();
                let detail = if task.heaviest.is_empty() {
                    String::new()
                } else {
                    format!(" · {}", task.heaviest)
                };
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .px(px(14.0))
                    .py(px(7.0))
                    .border_t_1()
                    .border_color(colors.border.opacity(0.5))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(12.5))
                            .text_color(colors.foreground)
                            .child(task.title.clone())
                            .child(
                                div()
                                    .flex_none()
                                    .text_color(colors.muted_foreground)
                                    .child(detail),
                            ),
                    )
                    .child(
                        div()
                            .font_family(cx.theme().fonts.mono.clone())
                            .text_size(px(12.0))
                            .text_color(colors.muted_foreground)
                            .child(size(task.memory_bytes)),
                    )
                    .child(
                        Button::new(SharedString::from(format!(
                            "machine-task-stop-{}",
                            task.workspace_id
                        )))
                        .variant(ButtonVariant::Outline)
                        .size(ButtonSize::Xs)
                        .text_size(11.5)
                        .disabled(stopping.is_some())
                        .on_click(cx.listener(move |settings, _, _, cx| {
                            settings.stop_task_on(key.clone(), target.clone(), cx)
                        }))
                        .child(
                            if stopping.as_deref() == Some(task.workspace_id.as_str()) {
                                "Parando…"
                            } else {
                                "Parar"
                            },
                        ),
                    )
                    .into_any_element()
            })
            .collect();
        let empty = rows.is_empty().then(|| {
            div()
                .px(px(14.0))
                .pb(px(10.0))
                .text_size(px(12.5))
                .text_color(colors.muted_foreground)
                .child("Nenhuma tarefa usando memória agora.")
        });
        card(cx)
            .debug_selector(|| "machine-running-now".into())
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .items_center()
                    .px(px(14.0))
                    .pt(px(10.0))
                    .pb(px(6.0))
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(12.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(colors.foreground)
                            .child("Rodando agora"),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(colors.muted_foreground)
                            .child("memória por tarefa"),
                    ),
            )
            .children(empty)
            .children(rows)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_says_how_many_run_and_the_memory() {
        let mut health = MachineHealth {
            memory_used: 41,
            memory_total: 100,
            ..Default::default()
        };
        assert_eq!(list_line(&health).as_deref(), Some("memória 41%"));
        health.tasks = vec![
            crate::data::machine_health::TaskUse {
                running: true,
                ..Default::default()
            };
            3
        ];
        assert_eq!(
            list_line(&health).as_deref(),
            Some("3 tarefas rodando · 41%")
        );
    }

    #[test]
    fn uptime_reads_in_days() {
        assert_eq!(uptime(60), None);
        assert_eq!(uptime(5 * 3600).as_deref(), Some("ligada há 5 horas"));
        assert_eq!(uptime(15 * 86400).as_deref(), Some("ligada há 15 dias"));
    }
}
