use super::*;
use crate::data::issue_hub::{IssueFilter, IssueItem, IssueList};

fn item(number: u32, assigned: bool) -> IssueItem {
    IssueItem {
        url: format!("https://github.com/acme/loja-api/issues/{number}"),
        number,
        title: format!("Issue {number}"),
        repository: "acme/loja-api".into(),
        repository_name: "loja-api".into(),
        repository_root: "/tmp/loja-api".into(),
        project_id: "p1".into(),
        base_branch: "main".into(),
        forge_login: None,
        author: Some("ana".into()),
        labels: vec!["bug".into()],
        updated_at: None,
        assigned_to_me: assigned,
        opened_by_me: false,
        task_workspace_id: None,
        task_name: None,
    }
}

#[gpui::test]
fn the_first_assigned_issue_is_picked_and_arrows_move(cx: &mut gpui::TestAppContext) {
    use crate::theme::{Theme, ThemePreference};
    cx.update(|cx| {
        cx.set_global(Theme::new(
            ThemePreference::Light,
            gpui::WindowAppearance::Light,
        ));
        crate::i18n::I18n::init(crate::i18n::Locale::PtBr, cx);
        crate::ui::text_input::bind_keys(cx);
    });
    let (hub, cx) = cx.add_window_view(IssueHub::new);
    hub.update(cx, |hub, cx| {
        hub.list = Some(Ok(IssueList {
            items: vec![item(142, true), item(138, false), item(131, true)],
            warnings: Vec::new(),
        }));
        hub.follow_selection(cx);
        assert_eq!(hub.selected.as_deref(), Some(item(142, true).url.as_str()));
        hub.step(1, cx);
        assert_eq!(hub.selected.as_deref(), Some(item(131, true).url.as_str()));
        hub.step(1, cx);
        assert_eq!(hub.selected.as_deref(), Some(item(131, true).url.as_str()));
        hub.set_filter(IssueFilter::All, cx);
        assert_eq!(hub.visible(cx).len(), 3);
    });
}
