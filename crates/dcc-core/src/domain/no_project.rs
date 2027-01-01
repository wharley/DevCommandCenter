//! A conversation without a project ("Sem projeto"): talking to an agent
//! about something that is of no repository. Underneath it is a task like
//! any other, in a folder of its own (`~/.dcc/conversas/<name>`) under a
//! project of its own that no list of projects shows. The project's id says
//! what it is, not the folder's place: the folder stays where it is when the
//! conversation becomes a project.

use std::path::{Component, Path, PathBuf};

use super::agent_conversation::home_agent_id;

pub const CONVERSATION_PROJECT_PREFIX: &str = "dcc-conversation-";

/// How many words of the request go in the folder's name.
const NAME_WORDS: usize = 4;
const NAME_LENGTH: usize = 40;
/// How much of the id goes there: two conversations of the same day and
/// words never share a folder.
const SHORT_ID: usize = 8;

/// `~/.dcc/conversas`
pub fn conversations_dir(home: &Path) -> PathBuf {
    home.join(".dcc").join("conversas")
}

pub fn conversation_project_id(id: &str) -> String {
    format!("{CONVERSATION_PROJECT_PREFIX}{id}")
}

/// The id of the conversation `project_id` is of, if it is one.
pub fn conversation_id(project_id: &str) -> Option<&str> {
    project_id
        .strip_prefix(CONVERSATION_PROJECT_PREFIX)
        .filter(|id| !id.is_empty())
}

pub fn is_conversation(project_id: &str) -> bool {
    conversation_id(project_id).is_some()
}

/// Whether `project_id` is a project of the person's: not a conversation's,
/// nor an agent's home. What every list of projects keeps.
pub fn is_persons_project(project_id: &str) -> bool {
    !is_conversation(project_id) && home_agent_id(project_id).is_none()
}

/// `2027-01-01-planilha-clientes-vps-4f2a9c1e`: the day, the request's first
/// words that say something and the id's start.
pub fn folder_name(day: &str, request: &str, id: &str) -> String {
    let short: String = id
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .take(SHORT_ID)
        .collect();
    let words = request_words(request);
    if words.is_empty() {
        format!("{day}-{short}")
    } else {
        format!("{day}-{words}-{short}")
    }
}

/// The words [`folder_name`] gave the folder, without the day and the id:
/// what a project made of it is called until the person says otherwise.
pub fn words_of_folder(folder: &str) -> Option<&str> {
    let (day, rest) = folder.split_at_checked(11)?;
    let dated = day.ends_with('-') && day.chars().all(|c| c.is_ascii_digit() || c == '-');
    let (words, _) = rest.rsplit_once('-').filter(|_| dated)?;
    (!words.is_empty()).then_some(words)
}

fn request_words(request: &str) -> String {
    let plain: String = request
        .chars()
        .map(without_accent)
        .collect::<String>()
        .to_lowercase();
    let mut name = String::new();
    for word in plain
        .split(|c: char| !c.is_ascii_alphanumeric())
        // "de", "a", "um": a folder's name does without them.
        .filter(|word| word.len() > 2)
        .take(NAME_WORDS)
    {
        let separator = usize::from(!name.is_empty());
        if name.len() + separator + word.len() > NAME_LENGTH {
            break;
        }
        if separator == 1 {
            name.push('-');
        }
        name.push_str(word);
    }
    name
}

fn without_accent(c: char) -> char {
    match c {
        'á' | 'à' | 'â' | 'ã' | 'ä' | 'Á' | 'À' | 'Â' | 'Ã' | 'Ä' => 'a',
        'é' | 'è' | 'ê' | 'ë' | 'É' | 'È' | 'Ê' | 'Ë' => 'e',
        'í' | 'ì' | 'î' | 'ï' | 'Í' | 'Ì' | 'Î' | 'Ï' => 'i',
        'ó' | 'ò' | 'ô' | 'õ' | 'ö' | 'Ó' | 'Ò' | 'Ô' | 'Õ' | 'Ö' => 'o',
        'ú' | 'ù' | 'û' | 'ü' | 'Ú' | 'Ù' | 'Û' | 'Ü' => 'u',
        'ç' | 'Ç' => 'c',
        'ñ' | 'Ñ' => 'n',
        other => other,
    }
}

/// Whether `root` is one conversation's folder: exactly one plain name under
/// `~/.dcc/conversas`. Nothing else is ever renamed or removed as one.
pub fn is_conversation_root(home: &Path, root: &Path) -> bool {
    let Ok(rest) = root.strip_prefix(conversations_dir(home)) else {
        return false;
    };
    let mut parts = rest.components();
    matches!(parts.next(), Some(Component::Normal(_))) && parts.next().is_none()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_conversation_is_known_by_its_project_id() {
        let project = conversation_project_id("c-1");
        assert_eq!(conversation_id(&project), Some("c-1"));
        assert!(!is_persons_project(&project));
        assert!(!is_persons_project("dcc-agent-a-1"));
        assert!(is_persons_project("devcommandcenter"));
        assert!(!is_conversation(CONVERSATION_PROJECT_PREFIX));
    }

    #[test]
    fn the_folder_is_named_after_the_day_and_the_request() {
        let id = "4f2a9c1e-77aa-4c0b-9f1d-000000000000";
        assert_eq!(
            folder_name("2027-01-01", "Planilha de clientes da VPS", id),
            "2027-01-01-planilha-clientes-vps-4f2a9c1e"
        );
        assert_eq!(
            folder_name("2027-01-01", "Revisão: preço & prazo", id),
            "2027-01-01-revisao-preco-prazo-4f2a9c1e"
        );
        // Nothing to name it after, or nothing that is safe in a path.
        assert_eq!(folder_name("2027-01-01", "", id), "2027-01-01-4f2a9c1e");
        assert_eq!(
            folder_name("2027-01-01", "../../.. 日本語", id),
            "2027-01-01-4f2a9c1e"
        );
        assert_eq!(
            words_of_folder("2027-01-01-planilha-clientes-vps-4f2a9c1e"),
            Some("planilha-clientes-vps")
        );
        assert_eq!(words_of_folder("2027-01-01-4f2a9c1e"), None);
        assert_eq!(words_of_folder("meu-projeto-antigo-x"), None);
        assert_eq!(words_of_folder("ação"), None);
        // One endless word never makes an endless name.
        assert_eq!(
            folder_name("2027-01-01", &"x".repeat(300), id),
            "2027-01-01-4f2a9c1e"
        );
    }

    #[test]
    fn only_one_folder_right_under_the_conversations_is_one() {
        let home = Path::new("/home/w");
        let dir = conversations_dir(home);
        assert!(is_conversation_root(home, &dir.join("2027-01-01-x")));
        assert!(!is_conversation_root(home, &dir));
        assert!(!is_conversation_root(home, &dir.join("a").join("b")));
        assert!(!is_conversation_root(home, &dir.join("..")));
        assert!(!is_conversation_root(home, Path::new("/home/w/projetos/x")));
    }
}
