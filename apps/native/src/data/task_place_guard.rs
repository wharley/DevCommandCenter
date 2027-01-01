//! A task lives on one computer: this Mac or a machine. What a screen reads
//! or does about a task goes to that computer (`TaskPlace`, `Source`,
//! `CheckoutReads`), never straight to this Mac's server or database, which
//! know nothing of a machine's tasks. This test finds a file that goes
//! straight there; a file is listed only with the reason it may.

use std::path::Path;

/// Goes to this Mac because what it asks is this Mac's.
const THIS_MACS: &[(&str, &[&str])] = &[
    (
        "where a task lives is decided, or the conversation's own computer asked",
        &[
            "data/task_place.rs",
            "data/conversation_source.rs",
            "data/conversation_live.rs",
            "data/machine_lists.rs",
            "data/machine_page.rs",
            "screens/code_column/place.rs",
            "screens/commit_view/mod.rs",
            "screens/stage/mod.rs",
            "screens/stage/save.rs",
            "screens/stage/remote_file.rs",
            "screens/skills/mod.rs",
            "screens/session_panel/mod.rs",
        ],
    ),
    (
        "the composer's or the conversation's endpoint comes first: the task's machine",
        &[
            "screens/composer/mod.rs",
            "screens/composer/settings.rs",
            "screens/composer/strips.rs",
            "screens/composer/limit_accounts.rs",
            "screens/conversation/approval_reason.rs",
            "screens/conversation/header/actions.rs",
            "screens/conversation/proposal_card.rs",
            "screens/conversation/requests.rs",
            "screens/conversation/rewind/mod.rs",
            "screens/conversation/side_panel/mod.rs",
            "screens/conversation/test_proof.rs",
            "screens/conversation/test_run_card.rs",
        ],
    ),
    (
        "reads this Mac's part, then asks each machine for its own",
        &[
            "data/actions.rs",
            "data/conversation.rs",
            "data/deletion.rs",
            "data/issue_hub.rs",
            "data/loader.rs",
            "data/project_removal.rs",
            "data/session_search.rs",
            "data/side_questions.rs",
            "data/task_changes.rs",
        ],
    ),
    (
        "asks this Mac to bring the files the machine has",
        &["screens/conversation/test_files.rs"],
    ),
    (
        "this Mac's projects, and where a new task starts",
        &[
            "data/notes.rs",
            "screens/new_task/clone_account.rs",
            "screens/new_task/conversation.rs",
            "screens/new_task/mod.rs",
            "screens/open_project/mod.rs",
            "screens/open_project/sources.rs",
            "screens/quick_composer/mod.rs",
            "screens/shell/notes.rs",
            "screens/sidebar/dialogs/project_edit/mod.rs",
        ],
    ),
    (
        "this Mac's team: its agents, their own conversations and routines",
        &[
            "data/agent_replies.rs",
            "data/routines.rs",
            "data/watches.rs",
            "screens/agent_page/mod.rs",
            "screens/agent_page/room.rs",
            "screens/agent_page/spend.rs",
            "screens/shell/check_in.rs",
            "screens/shell/routines.rs",
            "screens/shell/shipped.rs",
        ],
    ),
    (
        "this Mac's API first, then the one of the computer the agent lives on",
        &[
            "data/machine_reviews.rs",
            "screens/agent_page/editor.rs",
            "screens/shell/agents_menu_actions.rs",
        ],
    ),
    (
        "this Mac's forge: the hubs and the Reviewer's pull request reviews",
        &[
            "screens/issue_hub/mod.rs",
            "screens/pr_hub/mod.rs",
            "screens/shell/pr_watch.rs",
            "screens/shell/review_auto_send.rs",
            "screens/shell/review_requests.rs",
            "screens/shell/review_trigger.rs",
        ],
    ),
    (
        "this Mac itself: its server, settings, accounts, windows and devices",
        &[
            "app/menu_bar.rs",
            "app/quick_composer.rs",
            "data/host.rs",
            "data/provider_catalog.rs",
            "screens/browser/surface.rs",
            "screens/composer/account_usage.rs",
            "screens/composer/accounts.rs",
            "screens/device/agent.rs",
            "screens/menu_bar/mod.rs",
            "screens/settings/connectors/machine_sign_in.rs",
            "screens/settings/mod.rs",
            "screens/shell/browser_opens.rs",
            "screens/shell/cli_updates.rs",
            "screens/shell/computer.rs",
            "screens/shell/device.rs",
            "screens/shell/floating_terminal.rs",
            "screens/shell/mod.rs",
            "screens/shell/rules_check.rs",
            "screens/shell/terminal.rs",
            "screens/sidebar/memory_watch.rs",
            "screens/sidebar/usage_rings.rs",
        ],
    ),
];

fn goes_straight(source: &str) -> bool {
    // A file's own tests may build a database.
    let code = source
        .split("#[cfg(test)]\nmod tests {")
        .next()
        .unwrap_or("");
    code.lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .any(|line| {
            line.contains("DesktopApi::load")
                || line.contains("SqliteSessionRepo::open")
                || line.contains("SqliteWorkspaceRepo::open")
        })
}

fn visit(root: &Path, dir: &Path, found: &mut Vec<String>) {
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            visit(root, &path, found);
            continue;
        }
        let name = path
            .strip_prefix(root)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        let test = name.ends_with("tests.rs")
            || name.contains("/tests")
            || name.ends_with("task_place_guard.rs")
            || name == "test_support.rs";
        if name.ends_with(".rs") && !test && goes_straight(&std::fs::read_to_string(&path).unwrap())
        {
            found.push(name);
        }
    }
}

#[test]
fn a_tasks_screens_ask_the_computer_it_lives_on() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut found = Vec::new();
    visit(&root, &root, &mut found);
    let allowed: Vec<&str> = THIS_MACS
        .iter()
        .flat_map(|(_, files)| files.iter().copied())
        .collect();
    let new: Vec<&String> = found
        .iter()
        .filter(|file| !allowed.contains(&file.as_str()))
        .collect();
    assert!(
        new.is_empty(),
        "these go straight to this Mac; a machine's task needs `TaskPlace::api_of_task`, \
         `Source::of` or `CheckoutReads` (or say here why not): {new:?}"
    );
    let stale: Vec<&&str> = allowed
        .iter()
        .filter(|file| !found.iter().any(|name| name == *file))
        .collect();
    assert!(stale.is_empty(), "no longer needed here: {stale:?}");
}
