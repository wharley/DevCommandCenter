//! Which images a phone may pull a thumbnail of for a conversation
//! (`/api/v1/mobile/sessions/:id/attachment`): one a prompt of it attached
//! (`@path`), or one an answer of it cites (the pictures under an answer,
//! as the desktop's `reply_images` reads them). Never another file of the
//! Mac. An answer writes the path as it is, with spaces as `%20`, or from
//! `~/`; any of those counts.

/// The ways an answer may write `path`.
fn written_forms(path: &str, home: Option<&str>) -> Vec<String> {
    let mut forms = vec![path.to_string()];
    if path.contains(' ') {
        forms.push(path.replace(' ', "%20"));
    }
    if let Some(rest) = home
        .map(|home| home.trim_end_matches('/'))
        .filter(|home| !home.is_empty())
        .and_then(|home| path.strip_prefix(home))
        .filter(|rest| rest.starts_with('/'))
    {
        forms.push(format!("~{rest}"));
    }
    forms
}

/// `~/x.png` from this computer's home; any other path as it is.
pub(super) fn expand_home(path: &str) -> String {
    match (path.strip_prefix("~/"), std::env::var("HOME")) {
        (Some(rest), Ok(home)) if !home.is_empty() => {
            format!("{}/{rest}", home.trim_end_matches('/'))
        }
        _ => path.to_string(),
    }
}

/// Whether the session's prompts attached `path` or its answers cite it.
pub(super) fn session_shows_image(
    conn: &rusqlite::Connection,
    session_id: &str,
    path: &str,
) -> Result<bool, String> {
    let attached: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM dcc_session_events
             WHERE session_id = ?1 AND json_extract(kind_json, '$.type') = 'turn_started'
               AND instr(json_extract(kind_json, '$.prompt'), '@' || ?2) > 0)",
            rusqlite::params![session_id, path],
            |row| row.get(0),
        )
        .map_err(|e| e.to_string())?;
    if attached {
        return Ok(true);
    }
    let home = std::env::var("HOME").ok();
    for form in written_forms(path, home.as_deref()) {
        let cited: bool = conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM dcc_session_events
                 WHERE session_id = ?1
                   AND json_extract(kind_json, '$.type') = 'turn_assistant_message_completed'
                   AND instr(json_extract(kind_json, '$.content'), ?2) > 0)",
                rusqlite::params![session_id, form],
                |row| row.get(0),
            )
            .map_err(|e| e.to_string())?;
        if cited {
            return Ok(true);
        }
    }
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn conn(events: &[serde_json::Value]) -> rusqlite::Connection {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        conn.execute(
            "CREATE TABLE dcc_session_events (session_id TEXT, kind_json TEXT)",
            [],
        )
        .unwrap();
        for event in events {
            conn.execute(
                "INSERT INTO dcc_session_events VALUES ('s', ?1)",
                [event.to_string()],
            )
            .unwrap();
        }
        conn
    }

    #[test]
    fn an_image_a_prompt_attached_or_an_answer_cites_shows_and_no_other() {
        let conn = conn(&[
            serde_json::json!({ "type": "turn_started", "prompt": "olha @/tmp/a.png" }),
            serde_json::json!({
                "type": "turn_assistant_message_completed",
                "content": "Antes: ![antes](/Users/eu/app/antes%20se.png) e [depois](~/app/depois.png)"
            }),
            serde_json::json!({ "type": "turn_tool_call_completed", "output": "/Users/eu/segredo.png" }),
        ]);
        let shows = |path: &str| session_shows_image(&conn, "s", path).unwrap();
        assert!(shows("/tmp/a.png"));
        assert!(shows("/Users/eu/app/antes se.png"));
        assert!(written_forms("/Users/eu/app/depois.png", Some("/Users/eu"))
            .contains(&"~/app/depois.png".to_string()));
        // A file a tool read is not an answer's picture.
        assert!(!shows("/Users/eu/segredo.png"));
        assert!(!session_shows_image(&conn, "outra", "/tmp/a.png").unwrap());
    }
}
