//! What DCC tells an agent about work of its own or of the person's: the
//! pull request of a task it opened, an issue assigned to the person, a
//! task with no sign of life. The same words from the app's window and from
//! the server of a computer without one.

use super::check_in::{CheckIn, STALLED_MINUTES};

/// What the agent is told when the pull request of a task it opened is
/// there, with what the person asked it to do then.
pub fn opened_prompt(task: &str, request: &str, note: &str) -> String {
    format!(
        "[DCC] Pull request opened: \"{task}\" — {request}.\n\nThis is DCC, not a message from the person. The task \"{task}\" you opened ended its turn, and DCC committed its changes, pushed them and opened its pull request ({request}) in the person's name. For when a pull request opens, the person left you this: \"{note}\".\n\nDo that now with dcc_propose_reply (it goes as the person set for you), one reply per place: say the pull request is open, with its title and its link, and name who should review as the person said, the way that place marks people (look them up through the connector if you need their ids). Do not open a task, do not pass this on and do not review the pull request yourself. If what the person left cannot be done from here, tell them why in one line."
    )
}

/// What an agent is asked about an issue assigned to the person.
pub fn issue_prompt(issue: &CheckIn) -> String {
    format!(
        "[DCC] An issue was assigned to the person: {} — \"{}\" ({}).\n\nRead it. If it is work for one of the person's projects, open the task with dcc_open_task and a self-contained brief (it starts, or waits as a card, as the person set for you); if it is not, say why in one line. Answer in the person's language, short.",
        issue.place,
        issue.title,
        issue.url.as_deref().unwrap_or_default()
    )
}

/// What an agent is asked about a task with no sign of life.
pub fn stalled_prompt(task: &CheckIn) -> String {
    format!(
        "[DCC] The turn of this task (\"{}\") has been open with no sign of life for {} minutes. Look at what it was doing and say in a few lines whether it is stuck and what would unblock it. Work read-only: do not edit files, stop the turn or send it anything; the person decides. Answer in the person's language, short.",
        task.title,
        STALLED_MINUTES
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_agent_is_told_the_pull_request_and_what_the_person_asked() {
        let prompt = opened_prompt(
            "Corrigir CEP",
            "https://github.com/acme/app/pull/12",
            "avise no #tech marcando o Giovanni",
        );
        assert!(prompt.starts_with(
            "[DCC] Pull request opened: \"Corrigir CEP\" — https://github.com/acme/app/pull/12."
        ));
        assert!(prompt.contains("avise no #tech marcando o Giovanni"));
        assert!(prompt.contains("dcc_propose_reply"));
    }

    #[test]
    fn the_prompts_say_what_was_found_and_keep_the_person_in_charge() {
        let issue = CheckIn {
            key: "issue|u".into(),
            kind: crate::domain::check_in::CheckInKind::IssueAssigned,
            title: "Bug no frete".into(),
            place: "acme/app #4".into(),
            url: Some("https://github.com/acme/app/issues/4".into()),
            workspace_id: None,
            session_id: None,
            project_id: None,
            at: String::new(),
            unread: true,
        };
        let prompt = issue_prompt(&issue);
        assert!(prompt.starts_with("[DCC] An issue was assigned to the person: acme/app #4"));
        assert!(prompt.contains("dcc_open_task") && prompt.contains("as the person set for you"));
        let stalled = stalled_prompt(&issue);
        assert!(stalled.contains("read-only") && stalled.contains("20 minutes"));
    }
}
