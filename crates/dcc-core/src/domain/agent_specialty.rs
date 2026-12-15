//! An agent's specialty (Synara's mate scope and pinned skills): the folders
//! of the code that are its part (`apps/web/**`) and the project skills it
//! always applies. The Coordinator reads both to pick who gets a request,
//! and both go with every turn of the agent.

use std::collections::HashMap;

/// At most this many folders and this many skills (Synara pins 16).
pub const MAX_AGENT_PATHS: usize = 20;
pub const MAX_AGENT_SKILLS: usize = 16;
const MAX_PATH_CHARS: usize = 200;

/// Folders as the person typed them: trimmed, without a leading `./` or
/// `/`, one line each, no `..`, no repeats, in their order.
pub fn clean_paths(paths: Vec<String>) -> Result<Vec<String>, String> {
    let mut clean: Vec<String> = Vec::new();
    for path in paths {
        let path = path
            .trim()
            .trim_start_matches("./")
            .trim_start_matches('/')
            .to_string();
        if path.is_empty() || clean.contains(&path) {
            continue;
        }
        if path.chars().count() > MAX_PATH_CHARS
            || path.contains(['\n', '\r'])
            || path.split('/').any(|part| part == "..")
        {
            return Err(format!(
                "agent folder is not a path inside the project: {path}"
            ));
        }
        clean.push(path);
    }
    if clean.len() > MAX_AGENT_PATHS {
        return Err(format!("an agent keeps at most {MAX_AGENT_PATHS} folders"));
    }
    Ok(clean)
}

/// The text field's "apps/web/**, packages/ui/**" as a list.
pub fn split_paths(text: &str) -> Vec<String> {
    text.split([',', '\n'])
        .map(|path| path.trim().to_string())
        .filter(|path| !path.is_empty())
        .collect()
}

/// Skill names (the project's skill folders): lower-kebab, no repeats.
pub fn clean_skills(skills: Vec<String>) -> Result<Vec<String>, String> {
    let mut clean: Vec<String> = Vec::new();
    for skill in skills {
        let skill = skill.trim().to_string();
        if skill.is_empty() || clean.contains(&skill) {
            continue;
        }
        let kebab = skill.len() <= 64
            && skill
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
        if !kebab {
            return Err(format!("agent skill is not a skill name: {skill}"));
        }
        clean.push(skill);
    }
    if clean.len() > MAX_AGENT_SKILLS {
        return Err(format!("an agent pins at most {MAX_AGENT_SKILLS} skills"));
    }
    Ok(clean)
}

/// What the turn carries of the specialty; empty when it has none.
pub fn specialty_block(paths: &[String], skills: &[String]) -> String {
    let mut lines = Vec::new();
    if !paths.is_empty() {
        lines.push(format!(
            "Your part of the code: {}. Work there; when a change needs files outside it, say so before you touch them.",
            paths.join(", ")
        ));
    }
    if !skills.is_empty() {
        lines.push(format!(
            "Always apply these project skills, reading each one's SKILL.md before you start (in .devcommandcenter/skills, .claude/skills or .agents/skills): {}.",
            skills.join(", ")
        ));
    }
    lines.join("\n")
}

/// A teammate's projects as the person calls them, with the id (the folder's
/// name) when it differs: a request may name either.
fn projects_label(projects: &[String], names: &HashMap<String, String>) -> String {
    if projects.is_empty() {
        return "every project".to_string();
    }
    projects
        .iter()
        .map(|id| match names.get(id) {
            Some(name) if !name.eq_ignore_ascii_case(id) => format!("{name} ({id})"),
            Some(name) => name.clone(),
            None => id.clone(),
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// For whoever passes work on (the Coordinator first): each teammate's first
/// sentence of role, projects, folders and skills, one line each, so the
/// request goes to the one whose project and specialty fit. `names`: the
/// projects' names by id. `None` without teammates.
pub fn teammates_block(
    teammates: &[&super::agent::ResidentAgent],
    names: &HashMap<String, String>,
) -> Option<String> {
    if teammates.is_empty() {
        return None;
    }
    let lines: Vec<String> = teammates
        .iter()
        .map(|mate| {
            let role = mate.role.split(['\n', '.']).next().unwrap_or("").trim();
            let role: String = role.chars().take(160).collect();
            let mut line = if role.is_empty() {
                format!(
                    "- {}; projects: {}",
                    mate.name,
                    projects_label(&mate.projects, names)
                )
            } else {
                format!(
                    "- {}: {role}; projects: {}",
                    mate.name,
                    projects_label(&mate.projects, names)
                )
            };
            if !mate.paths.is_empty() {
                line.push_str(&format!("; folders: {}", mate.paths.join(", ")));
            }
            if !mate.skills.is_empty() {
                line.push_str(&format!("; skills: {}", mate.skills.join(", ")));
            }
            line
        })
        .collect();
    Some(format!(
        "What each teammate is for. Pass a request only to one who works in its project, the one whose specialty fits it best; when nobody works in that project, say so instead of passing it. When it spans two, split it and say who goes first:\n{}",
        lines.join("\n")
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| value.to_string()).collect()
    }

    #[test]
    fn folders_are_kept_as_typed_inside_the_project() {
        assert_eq!(
            clean_paths(split_paths(
                " ./apps/web/**, /packages/ui/** ,apps/web/**,\n"
            ))
            .unwrap(),
            strings(&["apps/web/**", "packages/ui/**"])
        );
        assert!(clean_paths(strings(&["../secrets"])).is_err());
        assert!(clean_paths(strings(&["a/../../b"])).is_err());
        let many: Vec<String> = (0..=MAX_AGENT_PATHS).map(|i| format!("p{i}")).collect();
        assert!(clean_paths(many).is_err());
    }

    #[test]
    fn skills_are_skill_names_without_repeats() {
        assert_eq!(
            clean_skills(strings(&["react-native", " tailwind ", "react-native", ""])).unwrap(),
            strings(&["react-native", "tailwind"])
        );
        assert!(clean_skills(strings(&["Not A Skill"])).is_err());
    }

    #[test]
    fn the_coordinator_reads_each_specialty() {
        assert!(teammates_block(&[], &HashMap::new()).is_none());
        let mut frontend: super::super::agent::ResidentAgent = serde_json::from_value(serde_json::json!({
            "id": "f", "name": "Frontend", "role": "You own the user interface. More.",
            "kickoffPrompt": "", "offerPrompt": "", "extraInstructions": "",
            "providerId": null, "model": null, "effort": null,
            "avatar": {"color": "blue", "arms": 4, "eyes": "round", "shape": "drop", "accessory": "none"},
            "preset": null, "createdAt": "", "updatedAt": ""
        }))
        .unwrap();
        frontend.paths = strings(&["apps/web/**"]);
        frontend.skills = strings(&["tailwind"]);
        let names = HashMap::from([
            ("loja-app".to_string(), "Checkout".to_string()),
            ("site".to_string(), "Site".to_string()),
        ]);
        let block = teammates_block(&[&frontend], &names).unwrap();
        assert!(block.ends_with("- Frontend: You own the user interface; projects: every project; folders: apps/web/**; skills: tailwind"), "{block}");
        // Two of a kind are told apart by their project.
        frontend.projects = strings(&["loja-app", "site", "gone"]);
        let block = teammates_block(&[&frontend], &names).unwrap();
        assert!(
            block.contains("; projects: Checkout (loja-app), Site, gone; folders:"),
            "{block}"
        );
    }

    #[test]
    fn the_turn_says_the_folders_and_the_skills() {
        assert_eq!(specialty_block(&[], &[]), "");
        let block = specialty_block(&strings(&["apps/web/**"]), &strings(&["tailwind"]));
        assert!(block.contains("Your part of the code: apps/web/**."));
        assert!(block.contains("project skills, reading each one's SKILL.md before you start ("));
    }
}
