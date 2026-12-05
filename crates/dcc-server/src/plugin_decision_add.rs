//! `dcc_decision_add`: a team decision written from the host, in the file DCC
//! reads (`.devcommandcenter/decisions/<name>.md`), in the checkout the agent
//! works in, so it rides in the commit with the change it came from. Every
//! later session there gets it, and so does a colleague who pulls. It is
//! put in the project's memory at once, when DCC's backend is up, so a
//! prompt about its subject brings it back.

use std::path::Path;

use dcc_core::domain::folder_project::FolderProject;
use dcc_core::domain::project_decisions::ProjectDecision;
use dcc_core::domain::project_rules::slug;
use dcc_infra::project_decisions::{
    decisions_root, decisions_source, load_decisions, save_decision,
};
use serde_json::{json, Value};

use crate::plugin_memory_tools::Post;
use crate::plugin_project::{folder_project, git_toplevel};

pub const DECISION_ADD_TOOL: &str = "dcc_decision_add";
/// Where the backend puts a project's decisions in its memory.
pub const DECISIONS_MEMORY_PATH: &str = "/api/v1/plugin/memory/decisions";

/// A folder's project, its checkout and the project's decisions.
pub struct FolderDecisions {
    pub project: FolderProject,
    pub checkout: String,
    pub decisions: Vec<ProjectDecision>,
}

pub fn folder_decisions(cwd: &Path, db_path: &Path) -> FolderDecisions {
    let project = folder_project(cwd, db_path);
    let checkout = git_toplevel(cwd).unwrap_or_else(|| project.root_path.clone());
    let decisions = load_decisions(decisions_source(&checkout, &project.root_path));
    FolderDecisions {
        project,
        checkout,
        decisions,
    }
}

/// The folder a session's decisions are read from, when there are any.
pub fn session_source(decisions: &FolderDecisions) -> Option<String> {
    if decisions.decisions.is_empty() {
        return None;
    }
    Some(decisions_source(&decisions.checkout, &decisions.project.root_path).to_string())
}

pub fn definition() -> Value {
    json!({
        "name": DECISION_ADD_TOOL,
        "description": "Write down a team decision (`.devcommandcenter/decisions/`): a choice this project's team made and why (\"prices are kept in cents, because of rounding at checkout\"), committed with the code so every session and every colleague gets it. Not for what only this session needs (use `dcc_memory_remember`), nor for what must always hold and be checked (that is a rule). Show the person the decision and write it only once they agree.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "title": { "type": "string", "description": "A short name for the decision, in the person's language." },
                "decision": { "type": "string", "description": "What was decided, in a sentence or two. Its first sentence is what sessions see in the list." },
                "why": { "type": "string", "description": "The reason, and what was weighed against it." },
                "replaces": { "type": "string", "description": "The file name (without .md) of the decision this one replaces, which then stops being given." },
                "path": { "type": "string", "description": "The folder you work in, when it is not the session's (absolute, or relative to it)." }
            },
            "required": ["title", "decision"],
            "additionalProperties": false
        }
    })
}

/// The tool's text, and whether it is an error.
pub fn call(
    arguments: &Value,
    folder: &Path,
    db_path: &Path,
    today: &str,
    post: Post<'_>,
) -> (String, bool) {
    let text = |key: &str| arguments[key].as_str().unwrap_or("").trim().to_string();
    let title = text("title")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let decided = text("decision");
    if title.is_empty() || decided.is_empty() {
        return ("A decision needs a `title` and a `decision`.".into(), true);
    }
    let FolderDecisions {
        project,
        checkout,
        decisions,
    } = folder_decisions(folder, db_path);
    if let Some(same) = decisions
        .iter()
        .find(|old| slug(&old.title) == slug(&title))
    {
        return (
            format!(
                "The project already has the decision \"{}\" (`{}.md`). Pick another title, or pass `replaces: \"{}\"` to replace it.",
                same.title, same.name, same.name
            ),
            true,
        );
    }
    let replaces = match text("replaces").trim_end_matches(".md") {
        "" => None,
        wanted => match decisions.iter().find(|old| old.name == wanted) {
            Some(old) => Some(old.name.clone()),
            None => {
                return (
                    format!(
                        "No decision `{wanted}` to replace. The project's: {}.",
                        names(&decisions)
                    ),
                    true,
                )
            }
        },
    };
    let why = text("why");
    let body = if why.is_empty() {
        decided
    } else {
        format!("{decided}\n\n{why}")
    };
    let decision = ProjectDecision {
        title,
        date: today.to_string(),
        replaces,
        body,
        ..ProjectDecision::default()
    };
    let name = match save_decision(&checkout, decision.clone()) {
        Ok(name) => name,
        Err(error) => return (error, true),
    };
    let saved = load_decisions(&checkout)
        .into_iter()
        .find(|saved| saved.name == name);
    if saved
        != Some(ProjectDecision {
            name: name.clone(),
            ..decision.clone()
        })
    {
        return (
            format!(
                "The decision `{name}` did not read back as written: check `{}` by hand.",
                decisions_root(&checkout).display()
            ),
            true,
        );
    }
    let remembered = post(
        DECISIONS_MEMORY_PATH,
        &json!({ "projectId": project.project_id, "checkout": checkout }),
    )
    .is_ok();
    let file = decisions_root(&checkout).join(format!("{name}.md"));
    let mut lines = vec![format!(
        "Decision \"{}\" saved in `{}`.",
        decision.title,
        file.display()
    )];
    if let Some(old) = &decision.replaces {
        lines.push(format!(
            "`{old}.md` stays in the folder as history and is no longer given to sessions."
        ));
    }
    lines.push(if remembered {
        "It is in the project's memory now, and new sessions here get it.".into()
    } else {
        "New sessions here get it; it reaches the memory when the next session starts.".into()
    });
    lines.push("Commit the file with the change for the rest of the team to get it.".into());
    (lines.join("\n"), false)
}

fn names(decisions: &[ProjectDecision]) -> String {
    if decisions.is_empty() {
        return "none yet".into();
    }
    decisions
        .iter()
        .map(|decision| format!("`{}`", decision.name))
        .collect::<Vec<_>>()
        .join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    fn git_folder() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        std::process::Command::new("git")
            .args(["init", "-q"])
            .current_dir(dir.path())
            .status()
            .unwrap();
        dir
    }

    #[test]
    fn a_decision_is_written_where_the_team_gets_it_and_sent_to_the_memory() {
        let dir = git_folder();
        let db = dir.path().join("none.sqlite");
        let sent = RefCell::new(Vec::new());
        let post = |path: &str, body: &Value| {
            sent.borrow_mut().push((path.to_string(), body.clone()));
            Ok(json!({ "kept": 1 }))
        };
        let (text, error) = call(
            &json!({ "title": "Preços em reais", "decision": "Preço em reais com duas casas." }),
            dir.path(),
            &db,
            "2026-10-01",
            &post,
        );
        assert!(!error, "{text}");
        assert!(text.contains("in the project's memory now"), "{text}");
        assert_eq!(sent.borrow()[0].0, DECISIONS_MEMORY_PATH);

        let down = |_: &str, _: &Value| Err("DCC did not answer".to_string());
        let (text, error) = call(
            &json!({ "title": "Preços em centavos", "decision": "Preço em centavos.",
                "why": "Arredondamento no checkout.", "replaces": "precos-em-reais" }),
            dir.path(),
            &db,
            "2026-12-04",
            &down,
        );
        assert!(!error, "{text}");
        assert!(text.contains("no longer given"), "{text}");
        assert!(text.contains("when the next session starts"), "{text}");
        let saved = load_decisions(&dir.path().to_string_lossy());
        let new = saved
            .iter()
            .find(|d| d.name == "precos-em-centavos")
            .unwrap();
        assert_eq!(new.replaces.as_deref(), Some("precos-em-reais"));
        assert_eq!(new.date, "2026-12-04");
        assert_eq!(
            new.body,
            "Preço em centavos.\n\nArredondamento no checkout."
        );
    }

    #[test]
    fn a_repeated_title_or_an_unknown_replacement_is_refused() {
        let dir = git_folder();
        let db = dir.path().join("none.sqlite");
        let ok = |_: &str, _: &Value| Ok(json!({}));
        let first = json!({ "title": "Fila no Trigger", "decision": "Trigger.dev." });
        assert!(!call(&first, dir.path(), &db, "2026-12-04", &ok).1);
        let (text, error) = call(&first, dir.path(), &db, "2026-12-04", &ok);
        assert!(
            error && text.contains("replaces: \"fila-no-trigger\""),
            "{text}"
        );
        let (text, error) = call(
            &json!({ "title": "Outra", "decision": "x", "replaces": "nada" }),
            dir.path(),
            &db,
            "2026-12-04",
            &ok,
        );
        assert!(error && text.contains("`fila-no-trigger`"), "{text}");
        let (_, error) = call(&json!({ "title": "t" }), dir.path(), &db, "2026-12-04", &ok);
        assert!(error);
    }
}
