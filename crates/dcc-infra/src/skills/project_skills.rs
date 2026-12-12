//! Every skill a project brings, to pin on an agent: DCC's own
//! (`.devcommandcenter/skills`) and the ones written straight in an agent's
//! folder (`.claude/skills`, `.agents/skills`, `.grok/skills`).

use std::fs;
use std::path::Path;

use super::{is_valid_skill_name, load_skills};

const NATIVE_FOLDERS: [&str; 3] = [".claude", ".agents", ".grok"];

/// `(name, description)`, each once, by name; DCC's own text first.
pub fn project_skills(project_root: &str) -> Vec<(String, String)> {
    let mut found: Vec<(String, String)> = load_skills(project_root)
        .into_iter()
        .map(|skill| (skill.name, skill.description))
        .collect();
    for folder in NATIVE_FOLDERS {
        let root = Path::new(project_root).join(folder).join("skills");
        let Ok(entries) = fs::read_dir(root) else {
            continue;
        };
        for entry in entries.filter_map(Result::ok) {
            // The folder's name: it is how the agent finds it.
            let name = entry.file_name().to_string_lossy().to_string();
            if !is_valid_skill_name(&name) || found.iter().any(|(kept, _)| *kept == name) {
                continue;
            }
            if let Ok(raw) = fs::read_to_string(entry.path().join("SKILL.md")) {
                found.push((name, description(&raw)));
            }
        }
    }
    found.sort_by(|a, b| a.0.cmp(&b.0));
    found
}

/// The frontmatter's description on one line; empty when there is none.
fn description(skill_md: &str) -> String {
    let yaml = skill_md
        .trim_start_matches('\u{feff}')
        .strip_prefix("---")
        .and_then(|rest| rest.split_once("\n---"))
        .map_or("", |(yaml, _)| yaml);
    serde_yaml::from_str::<serde_yaml::Value>(yaml)
        .ok()
        .and_then(|yaml| yaml.get("description")?.as_str().map(str::to_string))
        .unwrap_or_default()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skills_written_for_an_agent_are_listed_too() {
        let dir = tempfile::tempdir().unwrap();
        let write = |path: &str, text: &str| {
            let file = dir.path().join(path);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, text).unwrap();
        };
        write(
            ".devcommandcenter/skills/skills.json",
            r#"{"skills":[{"name":"design","description":"Telas","targetAgents":["claude"]}]}"#,
        );
        write(
            ".claude/skills/design/SKILL.md",
            "---\ndescription: copy\n---\nx",
        );
        write(
            ".claude/skills/pagamentos/SKILL.md",
            "---\nname: pagamentos\ndescription: >\n  Como o pagamento\n  funciona.\n---\nx",
        );
        write(".agents/skills/realtime/SKILL.md", "no frontmatter");
        write(".claude/skills/Not A Skill/SKILL.md", "x");
        write(".claude/skills/empty/notes.md", "x");
        let skills = project_skills(dir.path().to_str().unwrap());
        let skills: Vec<(&str, &str)> = skills
            .iter()
            .map(|(name, description)| (name.as_str(), description.as_str()))
            .collect();
        assert_eq!(
            skills,
            [
                ("design", "Telas"),
                ("pagamentos", "Como o pagamento funciona."),
                ("realtime", ""),
            ]
        );
    }
}
