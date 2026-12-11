//! "Biblioteca" in the agent's panel (Synara's Library view): the links said
//! in its conversation — pull requests, issues, docs — newest first, each
//! once, in "Esta semana" and "Antigas". A click opens it in the browser.

use chrono::Utc;
use gpui::{AnyElement, Context, SharedString, div, prelude::*, px};

use super::AgentPage;
use super::agent_info::{info_card, info_icon, info_row};
use crate::data::agents::AgentRecord;
use crate::i18n::{I18n, Locale, Translate};
use crate::theme::ActiveTheme;

/// The links in `text`, as written, without the punctuation that closes a
/// sentence or a Markdown link around them.
pub(super) fn links(text: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut rest = text;
    while let Some(start) = ["https://", "http://"]
        .iter()
        .filter_map(|scheme| rest.find(scheme))
        .min()
    {
        let tail = &rest[start..];
        let end = tail
            .find(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"' | '`' | ')' | ']'))
            .unwrap_or(tail.len());
        let link = tail[..end].trim_end_matches(['.', ',', ';', ':', '!', '?', '*', '\'']);
        if link.len() > "https://".len() {
            found.push(link.to_string());
        }
        rest = &tail[end..];
    }
    found
}

/// "github.com/owner/repo/pull/12" for the row; the scheme says nothing.
fn label(link: &str) -> String {
    link.trim_start_matches("https://")
        .trim_start_matches("http://")
        .trim_start_matches("www.")
        .trim_end_matches('/')
        .to_string()
}

fn icon(link: &str) -> &'static str {
    if link.contains("/pull/") {
        "git-pull-request"
    } else if link.contains("/issues/") {
        "circle-dot"
    } else {
        "link-2"
    }
}

impl AgentPage {
    /// Its conversation's links, the newest first, each once: (link, at).
    fn library_links(&self, agent: &AgentRecord, cx: &gpui::App) -> Vec<(String, String)> {
        let Some((room, _)) = &self.room else {
            return Vec::new();
        };
        let mut lines: Vec<(String, String)> = room
            .read(cx)
            .lines()
            .into_iter()
            .filter(|line| line.agent_id == agent.id)
            .flat_map(|line| {
                links(&line.text)
                    .into_iter()
                    .map(|link| (link, line.at.clone()))
                    .collect::<Vec<_>>()
            })
            .collect();
        lines.sort_by(|a, b| b.1.cmp(&a.1));
        let mut seen = std::collections::HashSet::new();
        lines.retain(|(link, _)| seen.insert(link.clone()));
        lines
    }

    pub(super) fn library_view(
        &mut self,
        agent: &AgentRecord,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let english = cx.global::<I18n>().locale() == Locale::En;
        let now = Utc::now();
        let now_ms = now.timestamp_millis();
        let mut week = Vec::new();
        let mut older = Vec::new();
        for (index, (link, at)) in self.library_links(agent, cx).into_iter().enumerate() {
            let when = crate::data::pr_hub::relative_date(Some(at.as_str()), now_ms, english);
            let open = link.clone();
            let row = info_row(
                SharedString::from(format!("agent-info-link-{index}")),
                info_icon(icon(&link), cx),
                SharedString::from(label(&link)),
                None,
                Some(when),
                false,
                cx,
            )
            .on_click(move |_, _, cx| cx.open_url(&open))
            .into_any_element();
            if super::agent_activity::this_week(&at, now) {
                week.push(row);
            } else {
                older.push(row);
            }
        }
        let colors = cx.theme().colors.clone();
        if week.is_empty() && older.is_empty() {
            return div()
                .debug_selector(|| "agent-info-library-empty".into())
                .py(px(24.0))
                .text_center()
                .text_size(px(12.0))
                .text_color(colors.muted_foreground)
                .child(cx.t("agents.info.libraryEmpty"))
                .into_any_element();
        }
        let week = (!week.is_empty()).then(|| {
            info_card(
                "agent-info-links-week",
                cx.t("agents.info.week"),
                week,
                None,
                cx,
            )
        });
        let older = (!older.is_empty()).then(|| {
            info_card(
                "agent-info-links-older",
                cx.t("agents.info.older"),
                older,
                None,
                cx,
            )
        });
        div()
            .debug_selector(|| "agent-info-library".into())
            .flex()
            .flex_col()
            .gap(px(12.0))
            .children(week)
            .children(older)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_links_said_are_found_without_what_closes_the_sentence() {
        assert_eq!(
            links(
                "Abri o [PR](https://github.com/a/b/pull/12). Veja https://docs.rs/gpui, e http://x.io!"
            ),
            [
                "https://github.com/a/b/pull/12",
                "https://docs.rs/gpui",
                "http://x.io"
            ]
        );
        assert!(links("nada aqui, nem https://").is_empty());
        assert_eq!(
            label("https://www.github.com/a/b/pull/12/"),
            "github.com/a/b/pull/12"
        );
        assert_eq!(icon("https://github.com/a/b/issues/3"), "circle-dot");
    }
}
