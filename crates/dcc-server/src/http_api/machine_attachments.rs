//! A prompt this computer's desktop sends to a task on a paired machine
//! names its pasted images and dropped files by their paths here (`@/…`),
//! which the machine's agent cannot read. On the way there (the app's
//! `…/proxy/…` calls, and what `machine_forward` hands over) each one is
//! saved on the machine (its `/api/v1/mobile/attachments`, as the phone's
//! are) and the prompt names the machine's copy. Only files of this
//! computer's own move: a path of the machine's never matches one of those
//! here. One that cannot go stops the send and says which, so the agent is
//! never left with a path it cannot open.

use std::collections::{BTreeMap, HashMap};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::time::Duration;

use super::*;

/// A prompt's files all go at once, over the same channel.
const UPLOAD_DEADLINE: Duration = Duration::from_secs(240);
/// A path is not longer than this (`PATH_MAX` on macOS).
const MAX_PATH: usize = 1024;

/// Whether a request sends a prompt to a conversation (`prompt` in its
/// body): a turn, one queued, guidance, or a question on the side.
pub(super) fn carries_prompt(method: &str, path: &str) -> bool {
    if method != "POST" {
        return false;
    }
    let action = |prefix: &str| {
        path.strip_prefix(prefix)
            .and_then(|rest| rest.split_once('/'))
            .map(|(_, action)| action)
    };
    matches!(
        action("/api/v1/sessions/"),
        Some("turns" | "queue" | "steer" | "side-questions")
    ) || action("/api/v1/side-questions/") == Some("turns")
}

/// The body with every file of this computer's its prompt names saved on
/// the machine and named there; as it came when nothing moves.
pub(super) async fn carried(
    backend: &HttpBackend,
    machine: &str,
    body: Vec<u8>,
) -> Result<Vec<u8>, HttpApiError> {
    let Ok(mut value) = serde_json::from_slice::<Value>(&body) else {
        return Ok(body);
    };
    let Some(prompt) = value.get("prompt").and_then(Value::as_str) else {
        return Ok(body);
    };
    let named = own_files(prompt, &own_folders());
    if named.is_empty() {
        return Ok(body);
    }
    let mut files: Vec<&str> = named.iter().map(|at| &prompt[at.clone()]).collect();
    files.sort_unstable();
    files.dedup();
    let sent = files.into_iter().map(|file| async move {
        upload(backend, machine, file)
            .await
            .map(|there| (file.to_string(), there))
    });
    let moved: HashMap<String, String> = futures::future::try_join_all(sent)
        .await?
        .into_iter()
        .collect();
    value["prompt"] = json!(rewrite(prompt, &named, &moved));
    serde_json::to_vec(&value).map_err(|error| HttpApiError::internal(error.to_string()))
}

/// Where this computer's own files are: the person's home, the temp folders
/// and the volumes they plug in.
fn own_folders() -> Vec<PathBuf> {
    [
        Some(std::env::temp_dir()),
        std::env::var_os("HOME").map(Into::into),
        Some("/tmp".into()),
        cfg!(target_os = "macos").then(|| "/Volumes".into()),
    ]
    .into_iter()
    .flatten()
    // A file dropped from Finder comes by its real path (`/private/tmp/…`).
    .flat_map(|root: PathBuf| [std::fs::canonicalize(&root).ok(), Some(root)])
    .flatten()
    .filter(|root| root.is_absolute() && root.components().count() > 1)
    .collect()
}

/// Where the prompt names (`@/…`) something that exists in `folders`. A path
/// may hold spaces ("WhatsApp Audio 2026-12-18 at 19.41.09.opus") with the
/// person's words right after it, so it is the longest run up to the line's
/// end that is there.
fn own_files(prompt: &str, folders: &[PathBuf]) -> Vec<Range<usize>> {
    let mut found = Vec::new();
    let mut from = 0;
    while let Some(at) = prompt[from..].find("@/").map(|at| from + at) {
        let start = at + 1;
        from = start;
        let opens = prompt[..at]
            .chars()
            .next_back()
            .is_none_or(|c| c.is_whitespace() || matches!(c, '(' | '"' | '\'' | '`'));
        if !opens {
            continue;
        }
        let line = prompt[start..].lines().next().unwrap_or_default();
        let ends = line
            .char_indices()
            .map(|(end, _)| end)
            .chain([line.len()])
            .take_while(|end| *end <= MAX_PATH)
            .filter(|end| ends_a_path(&line[*end..]))
            .collect::<Vec<_>>();
        let there = ends.into_iter().rev().find(|end| {
            let path = Path::new(&line[..*end]);
            folders
                .iter()
                .any(|root| path.starts_with(root) && path != root)
                && path.exists()
        });
        if let Some(end) = there {
            found.push(start..start + end);
            from = start + end;
        }
    }
    found
}

/// Whether a path may end where `rest` begins: at a space, or at
/// punctuation that closes the word (never `a.png` out of `a.png.bak`).
fn ends_a_path(rest: &str) -> bool {
    rest.trim_start_matches([',', '.', ';', ':', '!', '?', ')', '"', '\'', '`'])
        .chars()
        .next()
        .is_none_or(char::is_whitespace)
}

/// The prompt naming each moved file by its machine path.
fn rewrite(prompt: &str, named: &[Range<usize>], moved: &HashMap<String, String>) -> String {
    let mut out = String::with_capacity(prompt.len());
    let mut from = 0;
    for at in named {
        out.push_str(&prompt[from..at.start]);
        let local = &prompt[at.clone()];
        out.push_str(moved.get(local).map_or(local, String::as_str));
        from = at.end;
    }
    out.push_str(&prompt[from..]);
    out
}

/// The file saved on the machine: its path there, or why it cannot go.
async fn upload(backend: &HttpBackend, machine: &str, local: &str) -> Result<String, HttpApiError> {
    use base64::Engine as _;
    let name = Path::new(local)
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_default();
    let refused = |why: &str| {
        HttpApiError::BadRequest(format!(
            "“{name}” não foi para a máquina: {why}. Nada foi enviado ao agente."
        ))
    };
    let limit = crate::prompt_attachments::MAX_PHONE_ATTACHMENT_BYTES;
    let about = tokio::fs::metadata(local)
        .await
        .map_err(|error| refused(&error.to_string()))?;
    if about.is_dir() {
        return Err(refused("é uma pasta, e só arquivos vão"));
    }
    if about.len() > limit as u64 {
        return Err(refused(&format!("passa de {} MB", limit / (1024 * 1024))));
    }
    let bytes = tokio::fs::read(local)
        .await
        .map_err(|error| refused(&error.to_string()))?;
    if bytes.is_empty() {
        return Err(refused("está vazio"));
    }
    let body = json!({
        "name": name,
        "data": base64::engine::general_purpose::STANDARD.encode(&bytes),
    });
    let headers = BTreeMap::from([(
        CONTENT_TYPE.as_str().to_string(),
        "application/json".to_string(),
    )]);
    let answer = backend
        .machines()
        .request_within(
            machine,
            "POST",
            "/api/v1/mobile/attachments",
            headers,
            body.to_string().into_bytes(),
            UPLOAD_DEADLINE,
        )
        .await
        .map_err(|error| refused(&error.to_string()))?;
    let said: Value = serde_json::from_slice(&answer.body).unwrap_or(Value::Null);
    match said["path"].as_str() {
        Some(path) if (200..300).contains(&answer.status) => Ok(path.to_string()),
        _ => Err(refused(
            said["error"]["message"]
                .as_str()
                .unwrap_or("ela não aceitou o arquivo"),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_prompt_to_a_conversation_is_carried() {
        for path in [
            "/api/v1/sessions/s-1/turns",
            "/api/v1/sessions/s-1/queue",
            "/api/v1/sessions/s-1/steer",
            "/api/v1/sessions/s-1/side-questions",
            "/api/v1/side-questions/s-2/turns",
        ] {
            assert!(carries_prompt("POST", path), "{path}");
        }
        assert!(!carries_prompt("POST", "/api/v1/sessions/s-1/abort"));
        assert!(!carries_prompt("POST", "/api/v1/side-questions/s-2/close"));
        assert!(!carries_prompt("DELETE", "/api/v1/sessions/s-1/queue"));
    }

    fn named<'a>(prompt: &'a str, folder: &Path) -> Vec<&'a str> {
        own_files(prompt, &[folder.to_path_buf()])
            .into_iter()
            .map(|at| &prompt[at])
            .collect()
    }

    #[test]
    fn a_file_is_found_whole_even_with_spaces_and_words_after_it() {
        let dir = tempfile::tempdir().unwrap();
        let file = |name: &str| {
            let path = dir.path().join(name);
            std::fs::write(&path, "x").unwrap();
            path.to_string_lossy().to_string()
        };
        let image = file("dcc_img_1.png");
        let first = file("WhatsApp Audio 2026-12-18 at 19.41.09.opus");
        let second = file("WhatsApp Audio 2026-12-18 at 19.40.45.opus");
        let prompt = format!(
            "@{image} [18/12/26] fala pessoal (@{image})\nbom fds! @{first} @{second} e mais, ok?"
        );
        assert_eq!(
            named(&prompt, dir.path()),
            [&image, &image, &first, &second]
        );
        let end = format!("olha @{first}.");
        assert_eq!(named(&end, dir.path()), [&first]);
        // Nothing there, part of a word, or the folder itself.
        let other = format!("@{image}.bak a@{image} @{}", dir.path().display());
        assert!(named(&other, dir.path()).is_empty());
    }

    #[test]
    fn a_file_by_its_real_path_is_this_computers_too() {
        let file = tempfile::NamedTempFile::new().unwrap();
        let real = std::fs::canonicalize(file.path()).unwrap();
        for path in [file.path(), real.as_path()] {
            let prompt = format!("veja @{}", path.display());
            assert_eq!(own_files(&prompt, &own_folders()).len(), 1, "{prompt}");
        }
    }

    #[test]
    fn a_path_of_the_machines_never_moves() {
        let dir = tempfile::tempdir().unwrap();
        let prompt = "@/home/dcc/projeto/README.md @/etc/hosts @README.md";
        assert!(named(prompt, dir.path()).is_empty());
    }

    #[test]
    fn a_moved_file_is_named_by_its_path_on_the_machine() {
        let prompt = "veja @/tmp/a b.png e @/tmp/ab.png\n@README.md";
        let moved = HashMap::from([("/tmp/a b.png".to_string(), "/home/dcc/x.png".to_string())]);
        assert_eq!(
            rewrite(prompt, &[6..18, 22..33], &moved),
            "veja @/home/dcc/x.png e @/tmp/ab.png\n@README.md"
        );
    }
}
