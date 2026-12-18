//! A prompt this computer's desktop sends to a task on a paired machine
//! names its pasted images and dropped files by their paths here (`@/…`),
//! which the machine's agent cannot read. On the way there each one is saved
//! on the machine (its `/api/v1/mobile/attachments`, as the phone's are) and
//! the prompt names the machine's copy (`docs/PLANO_TAREFAS_NA_MAQUINA.md`,
//! F4). Only files of this computer's own (its temp folder or the person's
//! home) move: a path of the machine's never matches one of those here.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::time::Duration;

use super::*;

/// One file's trip to the machine.
const UPLOAD_DEADLINE: Duration = Duration::from_secs(60);

/// Whether a request to a session sends a prompt (`prompt` in its body).
pub(super) fn carries_prompt(method: &str, path: &str) -> bool {
    let Some(rest) = path.strip_prefix("/api/v1/sessions/") else {
        return false;
    };
    let action = rest.split_once('/').map(|(_, action)| action);
    method == "POST" && matches!(action, Some("turns" | "queue" | "steer"))
}

/// The body with every file of this computer's its prompt names saved on
/// the machine and named there; as it came when nothing moves.
pub(super) async fn carried(backend: &HttpBackend, machine: &str, body: Vec<u8>) -> Vec<u8> {
    let Ok(mut value) = serde_json::from_slice::<Value>(&body) else {
        return body;
    };
    let Some(prompt) = value.get("prompt").and_then(Value::as_str) else {
        return body;
    };
    let mut moved = HashMap::new();
    for local in own_files(prompt) {
        if moved.contains_key(&local) {
            continue;
        }
        if let Some(there) = upload(backend, machine, &local).await {
            moved.insert(local, there);
        }
    }
    if moved.is_empty() {
        return body;
    }
    value["prompt"] = json!(rewrite(prompt, &moved));
    serde_json::to_vec(&value).unwrap_or(body)
}

/// The `@/…` paths of the prompt that are files of this computer's own.
fn own_files(prompt: &str) -> Vec<String> {
    let roots: Vec<std::path::PathBuf> = [
        Some(std::env::temp_dir()),
        std::env::var_os("HOME").map(Into::into),
    ]
    .into_iter()
    .flatten()
    .filter(|root| root.is_absolute() && root.components().count() > 1)
    .collect();
    mentioned(prompt)
        .into_iter()
        .filter(|path| {
            let path = Path::new(path);
            roots.iter().any(|root| path.starts_with(root)) && path.is_file()
        })
        .collect()
}

/// Every `@/…` path, as the providers read it: up to the first space.
fn mentioned(prompt: &str) -> Vec<String> {
    prompt
        .split_whitespace()
        .filter_map(|word| word.strip_prefix('@'))
        .filter(|path| path.starts_with('/'))
        .map(str::to_string)
        .collect()
}

/// The prompt naming each moved file by its machine path.
fn rewrite(prompt: &str, moved: &HashMap<String, String>) -> String {
    let mut out = String::with_capacity(prompt.len());
    let mut word = String::new();
    let flush = |out: &mut String, word: &mut String| {
        match word.strip_prefix('@').and_then(|path| moved.get(path)) {
            Some(there) => {
                out.push('@');
                out.push_str(there);
            }
            None => out.push_str(word),
        }
        word.clear();
    };
    for c in prompt.chars() {
        if c.is_whitespace() {
            flush(&mut out, &mut word);
            out.push(c);
        } else {
            word.push(c);
        }
    }
    flush(&mut out, &mut word);
    out
}

/// The file saved on the machine: its path there.
async fn upload(backend: &HttpBackend, machine: &str, local: &str) -> Option<String> {
    use base64::Engine as _;
    let bytes = tokio::fs::read(local).await.ok()?;
    if bytes.is_empty() || bytes.len() > crate::prompt_attachments::MAX_PHONE_ATTACHMENT_BYTES {
        return None;
    }
    let name = Path::new(local).file_name()?.to_string_lossy().to_string();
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
            serde_json::to_vec(&body).ok()?,
            UPLOAD_DEADLINE,
        )
        .await
        .ok()
        .filter(|answer| (200..300).contains(&answer.status))?;
    let saved: Value = serde_json::from_slice(&answer.body).ok()?;
    saved["path"].as_str().map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_prompt_to_a_session_is_carried() {
        assert!(carries_prompt("POST", "/api/v1/sessions/s-1/turns"));
        assert!(carries_prompt("POST", "/api/v1/sessions/s-1/queue"));
        assert!(carries_prompt("POST", "/api/v1/sessions/s-1/steer"));
        assert!(!carries_prompt("POST", "/api/v1/sessions/s-1/abort"));
        assert!(!carries_prompt("DELETE", "/api/v1/sessions/s-1/queue"));
    }

    #[test]
    fn a_moved_file_is_named_by_its_path_on_the_machine() {
        let prompt = "veja @/tmp/a.png e @/tmp/ab.png\n@README.md";
        assert_eq!(mentioned(prompt), ["/tmp/a.png", "/tmp/ab.png"]);
        let moved = HashMap::from([("/tmp/a.png".to_string(), "/home/dcc/x.png".to_string())]);
        assert_eq!(
            rewrite(prompt, &moved),
            "veja @/home/dcc/x.png e @/tmp/ab.png\n@README.md"
        );
    }

    #[test]
    fn a_path_of_the_machines_never_moves() {
        let file = std::env::temp_dir().join(format!("dcc-carry-{}.txt", uuid::Uuid::new_v4()));
        std::fs::write(&file, "x").unwrap();
        let local = file.to_string_lossy().to_string();
        let prompt = format!("@{local} @/home/dcc/projeto/README.md @/etc/hosts");
        assert_eq!(own_files(&prompt), [local]);
        std::fs::remove_file(file).unwrap();
    }
}
